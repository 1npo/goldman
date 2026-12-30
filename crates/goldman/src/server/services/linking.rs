//! Linking Items: Link's tokens and results, and the Items in the token store.

use std::collections::HashSet;

use serde_json::Value;

use super::{Backend, ItemState, LinkImport, LinkedItems, Services};
use crate::config::PlaidEnvironment;
use crate::domain::{Account, ItemSource};
use crate::error::{Error, Result};
use crate::protocol::{LinkResult, LinkedAccount, LinkedView};
use crate::server::api::Event;
use crate::server::link::{
    USER_ID, metadata_accounts, metadata_institution, takeovers, token_accounts,
};
use crate::services::plaid::{Plaid, PlaidError};
use crate::services::tokens::{TokenAccount, TokenEntry};
use crate::storage::{Database, Tx as _};

impl<B: Backend, D: Database> Services<B, D> {
    pub(super) fn entry_for(&self, item_id: &str) -> Result<TokenEntry> {
        self.backend
            .entries()?
            .into_iter()
            .find(|e| e.item_id == item_id)
            .ok_or_else(|| self.no_item(item_id))
    }

    pub(super) fn no_item(&self, ids: &str) -> Error {
        Error::NotFound(format!(
            "No {} Item {ids} (see goldman link list)",
            self.settings.environment
        ))
    }

    /// Fills in the institution and accounts from Plaid and saves them. Best effort:
    /// a failure is a warning, and the link stays.
    fn enrich(
        &self,
        plaid: &B::Plaid,
        entry: TokenEntry,
        warnings: &mut Vec<String>,
    ) -> TokenEntry {
        let looked_up = (|| {
            let item = plaid.get_item(&entry.access_token)?;
            let institution_id = item.institution_id.or_else(|| entry.institution_id.clone());
            let name = match &institution_id {
                Some(id) => plaid
                    .institution_name(id)?
                    .or_else(|| entry.institution_name.clone()),
                None => entry.institution_name.clone(),
            };
            let accounts: Vec<TokenAccount> =
                token_accounts(&plaid.get_accounts(&entry.access_token)?);
            Ok::<_, PlaidError>((institution_id, name, accounts))
        })();
        let (institution_id, institution_name, accounts) = match looked_up {
            Ok(found) => found,
            Err(e) => {
                tracing::warn!("Item {} details lookup failed: {e}", entry.item_id);
                warnings.push(format!(
                    "Could not look up account details (the link is saved): {e}"
                ));
                return entry;
            }
        };
        let enriched = TokenEntry {
            institution_id,
            institution_name,
            accounts: if accounts.is_empty() {
                entry.accounts.clone()
            } else {
                accounts
            },
            ..entry.clone()
        };
        match self.backend.save_entry(enriched.clone()) {
            Ok(()) => enriched,
            Err(e) => {
                tracing::warn!("Could not save details for Item {}: {e}", entry.item_id);
                warnings.push(format!("Could not save account details: {e}"));
                entry
            }
        }
    }

    /// The accounts a link being made may carry on from, each with its institution's
    /// id: those of the Items it replaces and of Items no longer in the token store.
    fn gone_accounts(&self, replaces: &[String]) -> Result<Vec<(Option<String>, Account)>> {
        let held: HashSet<String> = self
            .backend
            .all_entries()?
            .into_iter()
            .map(|e| e.item_id)
            .filter(|id| !replaces.contains(id))
            .collect();
        let tx = self.db.begin()?;
        let mut gone = Vec::new();
        for item in tx.items()? {
            if item.source != ItemSource::Plaid || held.contains(&item.item_id) {
                continue;
            }
            for account in tx.accounts(Some(&item.item_id), true)? {
                gone.push((item.institution_id.clone(), account));
            }
        }
        Ok(gone)
    }

    /// Removes an Item at Plaid (one Plaid no longer knows is fine), then from the
    /// token store.
    fn remove_linked(&self, plaid: &B::Plaid, entry: &TokenEntry) -> Result<()> {
        match plaid.remove_item(&entry.access_token) {
            Err(e) if e.code.as_deref() != Some("ITEM_NOT_FOUND") => return Err(e.into()),
            Err(_) => tracing::info!("Item {} was already removed at Plaid", entry.item_id),
            Ok(()) => {}
        }
        self.backend.remove_entry(&entry.item_id)?;
        tracing::info!("Removed Item {}", entry.item_id);
        Ok(())
    }

    fn view(&self, entry: &TokenEntry) -> LinkedView {
        LinkedView::of(entry, self.clock.now().time_zone())
    }

    fn remove_replaced(&self, plaid: &B::Plaid, old: &TokenEntry, warnings: &mut Vec<String>) {
        if let Err(e) = self.remove_linked(plaid, old) {
            tracing::warn!("Could not remove replaced Item {}: {e}", old.item_id);
            warnings.push(format!(
                "The old link ({}) could not be removed and is still listed: {e}",
                old.item_id
            ));
        }
    }

    pub(super) fn link_token(&self, item_id: Option<&str>) -> Result<String> {
        let access = item_id
            .map(|id| self.entry_for(id))
            .transpose()?
            .map(|e| e.access_token);
        let plaid = self.backend.plaid()?;
        Ok(plaid.create_link_token(USER_ID, access.as_ref())?)
    }

    pub(super) fn link_exchange(
        &self,
        public_token: &str,
        metadata: &Value,
        replaces: &[String],
    ) -> Result<LinkResult> {
        let plaid = self.backend.plaid()?;
        let old = replaces
            .iter()
            .map(|id| self.entry_for(id))
            .collect::<Result<Vec<_>>>()?;
        // Read before Plaid is asked, so that a failure here leaves nothing half done.
        let gone = self.gone_accounts(replaces)?;
        let (item_id, access_token) = plaid.exchange_public_token(public_token)?;
        let (institution_id, institution_name) = metadata_institution(metadata);
        let now = self.now();
        let mut entry = TokenEntry {
            institution_id,
            institution_name,
            accounts: metadata_accounts(metadata),
            linked_at: Some(now),
            updated_at: Some(now),
            replaces: old.iter().map(|e| e.item_id.clone()).collect(),
            ..TokenEntry::new(&item_id, access_token, self.settings.environment)
        };
        // From what Link reported, so that the first save already says what to hide.
        take_over(&mut entry, &gone);
        if let Err(e) = self.backend.save_entry(entry.clone()) {
            tracing::error!("Item {item_id} was linked but could not be saved: {e}");
            return Err(Error::TokenStore(format!(
                "The account was linked at Plaid (Item {item_id}) but the token store could \
                 not be written: {e}. Remove the Item at Plaid and link again."
            )));
        }
        tracing::info!("Linked Item {item_id}");
        let mut warnings = Vec::new();
        let mut entry = self.enrich(&plaid, entry, &mut warnings);
        // Again from Plaid's own account list, which is what a sync stores.
        let recorded = entry.resumes.clone();
        let unmatched = take_over(&mut entry, &gone);
        if entry.resumes != recorded
            && let Err(e) = self.backend.save_entry(entry.clone())
        {
            tracing::warn!("Could not save what Item {item_id} takes over: {e}");
            warnings.push(format!(
                "Could not save which accounts this link carries on: {e}"
            ));
        }
        if !unmatched.is_empty() {
            warnings.push(format!(
                "Not matched to a removed account, so nothing was hidden: {}",
                unmatched.join(", ")
            ));
        }
        for o in &old {
            self.remove_replaced(&plaid, o, &mut warnings);
        }
        self.events.send(Event::LinkChanged);
        Ok(LinkResult {
            item_id,
            institution_name: entry.institution_name,
            accounts: entry.accounts.into_iter().filter_map(|a| a.name).collect(),
            warnings,
        })
    }

    pub(super) fn link_items(&self) -> Result<LinkedItems> {
        Ok(LinkedItems {
            environment: self.settings.environment.to_string(),
            location: self.backend.token_location(),
            items: self
                .backend
                .entries()?
                .iter()
                .map(|e| self.view(e))
                .collect(),
        })
    }

    pub(super) fn link_duplicates(&self, metadata: &Value) -> Result<Vec<LinkedView>> {
        let entries = self.backend.entries()?;
        Ok(crate::server::link::duplicates(&entries, metadata)
            .into_iter()
            .map(|e| self.view(e))
            .collect())
    }

    pub(super) fn link_update_done(&self, item_id: &str) -> Result<Vec<String>> {
        let entry = self.entry_for(item_id)?;
        let mut warnings = Vec::new();
        let accounts = match self.backend.plaid()?.get_accounts(&entry.access_token) {
            Ok(found) => token_accounts(&found),
            Err(e) => {
                tracing::warn!("Item {item_id} account refresh failed: {e}");
                warnings.push(format!("Could not refresh the account list: {e}"));
                Vec::new()
            }
        };
        let updated = TokenEntry {
            accounts: if accounts.is_empty() {
                entry.accounts.clone()
            } else {
                accounts
            },
            updated_at: Some(self.now()),
            ..entry
        };
        self.backend.save_entry(updated)?;
        self.events.send(Event::LinkChanged);
        Ok(warnings)
    }

    pub(super) fn link_status(&self) -> Result<Vec<ItemState>> {
        let entries = self.backend.entries()?;
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let plaid = self.backend.plaid()?;
        Ok(entries
            .iter()
            .map(|e| ItemState {
                item_id: e.item_id.clone(),
                status: match plaid.get_item(&e.access_token) {
                    Ok(item) => item.error_code.unwrap_or_else(|| "ok".to_owned()),
                    Err(error) => error.code.unwrap_or_else(|| "UNKNOWN".to_owned()),
                },
            })
            .collect())
    }

    pub(super) fn link_remove(&self, item_id: &str) -> Result<()> {
        let entry = self.entry_for(item_id)?;
        self.remove_linked(&self.backend.plaid()?, &entry)?;
        self.events.send(Event::LinkChanged);
        Ok(())
    }

    pub(super) fn link_reset_login(&self, item_id: &str) -> Result<()> {
        if self.settings.environment != PlaidEnvironment::Sandbox {
            return Err(Error::Invalid(
                "reset-login works only with plaid.environment = \"sandbox\"".to_owned(),
            ));
        }
        let entry = self.entry_for(item_id)?;
        self.backend
            .plaid()?
            .sandbox_reset_login(&entry.access_token)?;
        Ok(())
    }

    pub(super) fn link_import(&self, document: &str, dry_run: bool) -> Result<LinkImport> {
        let location = self.backend.token_location();
        let incoming = crate::services::tokens::parse_document(document, "The upload")
            .map_err(|e| Error::Invalid(e.to_string()))?;
        let existing = self.backend.all_entries()?;
        let (new, held): (Vec<TokenEntry>, Vec<TokenEntry>) = incoming
            .into_iter()
            .partition(|e| existing.iter().all(|x| x.item_id != e.item_id));
        let mut report = LinkImport {
            location,
            skipped: held.len(),
            new: new.iter().map(|e| self.view(e)).collect(),
            ..LinkImport::default()
        };
        if dry_run || new.is_empty() {
            return Ok(report);
        }
        for entry in &new {
            self.backend.save_entry(entry.clone())?;
        }
        tracing::info!("Imported {} Item(s)", new.len());
        self.events.send(Event::LinkChanged);
        let current: Vec<&TokenEntry> = new
            .iter()
            .filter(|e| e.environment == self.settings.environment)
            .collect();
        if current.is_empty() {
            return Ok(report);
        }
        let plaid = match self.backend.plaid() {
            Ok(plaid) => plaid,
            Err(e) => {
                report.lookup_skipped = Some(e.to_string());
                return Ok(report);
            }
        };
        for entry in current {
            let mut warnings = Vec::new();
            self.enrich(&plaid, entry.clone(), &mut warnings);
            report.warnings.extend(
                warnings
                    .into_iter()
                    .map(|w| format!("{}: {w}", entry.item_id)),
            );
        }
        Ok(report)
    }
}

impl LinkedView {
    fn of(entry: &TokenEntry, zone: &jiff::tz::TimeZone) -> Self {
        Self {
            item_id: entry.item_id.clone(),
            environment: entry.environment.to_string(),
            institution_id: entry.institution_id.clone(),
            institution_name: entry.institution_name.clone(),
            accounts: entry
                .accounts
                .iter()
                .map(|a| LinkedAccount {
                    account_id: a.account_id.clone(),
                    name: a.name.clone(),
                    official_name: a.official_name.clone(),
                    mask: a.mask.clone(),
                    subtype: a.subtype.clone(),
                    kind: a.kind.clone(),
                })
                .collect(),
            linked: entry
                .linked_at
                .map(|at| at.to_zoned_datetime(zone.clone()).date()),
        }
    }
}

/// Records on `entry` the accounts it takes over of `gone` (see [`takeovers`]), and
/// returns what to call those of its accounts that no single one matches.
fn take_over(entry: &mut TokenEntry, gone: &[(Option<String>, Account)]) -> Vec<String> {
    let here: Vec<Account> = gone
        .iter()
        .filter(|(institution, _)| institution.is_some() && *institution == entry.institution_id)
        .map(|(_, account)| account.clone())
        .collect();
    let (resumes, unmatched) = takeovers(&entry.accounts, &here);
    let unmatched = unmatched
        .into_iter()
        .map(|a| {
            let name = a.name.as_deref().unwrap_or(&a.account_id);
            match &a.mask {
                Some(mask) => format!("{name} ··{mask}"),
                None => name.to_owned(),
            }
        })
        .collect();
    entry.resumes = Some(resumes);
    unmatched
}

/// How messages name an Item: the institution, else the id.
pub(super) fn item_label(entry: &TokenEntry) -> String {
    format!(
        "{} ({})",
        entry.institution_name.as_deref().unwrap_or("Item"),
        entry.item_id
    )
}
