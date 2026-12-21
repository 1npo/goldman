//! Reference data and the dashboard status: categories, accounts, and the state of
//! each bank connection.

use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Params, Store, blocking};
use crate::domain::classify::review_queue;
use crate::domain::{ItemSource, ItemStatus};
use crate::storage::Tx;

#[derive(Deserialize)]
pub(super) struct Archived {
    #[serde(default)]
    include_archived: bool,
}

pub(super) async fn categories<D: Store>(
    State(state): State<AppState<D>>,
    Params(p): Params<Archived>,
) -> Result<Json<Value>, ApiError> {
    let list = blocking(move || state.db.begin()?.categories(p.include_archived)).await?;
    Ok(Json(json!(list)))
}

#[derive(Deserialize)]
pub(super) struct TransactionCategoryParams {
    #[serde(default)]
    include_archived: bool,
    /// Give each one `transactions`, how many it has.
    #[serde(default)]
    counts: bool,
}

pub(super) async fn transaction_categories<D: Store>(
    State(state): State<AppState<D>>,
    Params(p): Params<TransactionCategoryParams>,
) -> Result<Json<Value>, ApiError> {
    let list = blocking(move || {
        let tx = state.db.begin()?;
        let categories = tx.transaction_categories(p.include_archived)?;
        if !p.counts {
            return Ok(json!(categories));
        }
        let counts = tx.transaction_counts()?;
        Ok(categories
            .iter()
            .map(|c| {
                let mut row = json!(c);
                row["transactions"] = json!(counts.get(&c.id).copied().unwrap_or(0));
                row
            })
            .collect())
    })
    .await?;
    Ok(Json(list))
}

#[derive(Deserialize)]
pub(super) struct Retired {
    #[serde(default)]
    include_retired: bool,
}

pub(super) async fn accounts<D: Store>(
    State(state): State<AppState<D>>,
    Params(p): Params<Retired>,
) -> Result<Json<Value>, ApiError> {
    let list = blocking(move || state.db.begin()?.accounts(None, p.include_retired)).await?;
    Ok(Json(json!(list)))
}

/// Every Item, removed ones included.
pub(super) async fn items<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let list = blocking(move || state.db.begin()?.items()).await?;
    Ok(Json(json!(list)))
}

/// Transactions that wait for a transaction category, oldest first.
pub(super) async fn review<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let queue = blocking(move || review_queue(&state.db.begin()?)).await?;
    let list: Vec<_> = queue
        .into_iter()
        .map(|q| json!({"transaction": q.transaction, "account_name": q.account_name}))
        .collect();
    Ok(Json(json!(list)))
}

/// When each bank last synced and its status, which connections need attention, how many
/// transactions wait for a category, and the Plaid environment (null when unknown).
pub(super) async fn status<D: Store>(
    State(state): State<AppState<D>>,
) -> Result<Json<Value>, ApiError> {
    let webhooks = super::runtime::webhooks(&state);
    let environment = state.ops.as_ref().and_then(|ops| ops.environment());
    let mut body = blocking(move || {
        let tx = state.db.begin()?;
        let mut last_sync = Vec::new();
        let mut attention = Vec::new();
        for item in tx.items()? {
            if item.status == ItemStatus::Removed || item.source != ItemSource::Plaid {
                continue;
            }
            let synced = tx.sync_cursor(&item.item_id)?.map(|c| c.last_synced_at);
            last_sync.push(json!({
                "item_id": item.item_id,
                "institution": item.institution_name.as_deref().unwrap_or(&item.item_id),
                "status": item.status,
                "last_synced_at": synced,
            }));
            if item.status != ItemStatus::Ok {
                attention.push(item);
            }
        }
        Ok(json!({
            "last_sync": last_sync,
            "attention": attention,
            "review_count": review_queue(&tx)?.len(),
        }))
    })
    .await?;
    body["webhooks"] = webhooks;
    body["environment"] = json!(environment);
    Ok(Json(body))
}
