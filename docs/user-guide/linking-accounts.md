# Linking accounts

Part of the [goldman user guide](../USER_GUIDE.md).

- [Fix a login](#fix-a-login)
- [Remove an account](#remove-an-account)
- [Import Items from the Plaid Quickstart](#import-items-from-the-plaid-quickstart)
- [Banks that use OAuth](#banks-that-use-oauth)
- [Where tokens are stored](#where-tokens-are-stored)

## Fix a login

When a bank needs you to log in again (a changed password, expired consent, or new security questions), the Item's status on the page reads **Needs your login**. Click **Fix login** on that Item and log in again. The Item keeps its id and its history. Fix login also lets you add or remove accounts at that institution.

To try this in sandbox, force a sandbox Item into the "login needed" state first:

```sh
goldman link list                      # find the Item id
goldman link reset-login <ITEM_ID>
```

## Remove an account

Click **Remove** on the Item and confirm, or from the command line:

```sh
goldman link remove <ITEM_ID>
```

The server asks Plaid to delete the Item (its access token stops working and Plaid stops billing for it), then deletes it from the token entry. If Plaid has already deleted the Item, it just deletes the entry. This cannot be undone; to get the account back, link it again (see [Linking a bank again](syncing.md#linking-a-bank-again)). The Item's transactions stay.

## Import Items from the Plaid Quickstart

If you linked accounts with the Plaid Quickstart app and its saved `tokens.json`, import those Items instead of relinking them. Run this where the file is; goldman reads it there and sends it to the server:

```sh
goldman link import ~/quickstart/tokens.json
```

```text
ITEM    ENVIRONMENT  INSTITUTION          LINKED
8RqXyz  sandbox      First Platypus Bank  2026-11-22
Import these 1 Item(s) into the pass entry goldman/token.json? [y/N]: y
Imported 1 Item(s).
```

goldman never prints the tokens. Items already in the token entry are skipped. For imported Items in the server's environment, the server then looks up their account names (this needs the Plaid keys; without them it says `Skipped looking up account details` and the import still succeeds).

## Banks that use OAuth

Some banks have you log in on their own site (OAuth). In a desktop browser, Plaid opens that login in a pop-up window and needs no redirect, so these banks link from the `goldman link` page like any other. The desktop app opens it in a window of its own.

What goldman lacks is an OAuth redirect page, which Plaid needs when the bank's login can't open in a pop-up (a phone's browser, or a browser that blocks the pop-up).

- Allow pop-ups for `127.0.0.1` if the bank's login doesn't appear.
- `plaid.redirect_uri` in `config.toml` is ignored (goldman warns when it is set).

## Where tokens are stored

The server keeps the access token for every linked Item in one [`pass`](https://www.passwordstore.org/) entry, `goldman/token.json` (`token_entry` in the config), encrypted to your GnuPG key like your other `pass` entries. An access token is a permanent key to read that Item's accounts.

The entry is a JSON document that also records each Item's environment, institution, accounts, link time, and which older accounts it takes over. goldman only uses the Items whose environment matches `plaid.environment`, so sandbox and production Items share the entry. Clients never see it.

- The server reads it with `gpg --decrypt`, the same way `pass show` does, so the store must be unlocked: run `encamp secrets unlock` on the server once per boot (see the [encamp secrets guide](https://github.com/1npo/encamp/blob/main/docs/guides/secrets.md)).

  If it is locked, commands that need it stop with ``Cannot read the pass entry goldman/token.json. If the password store is locked, run `encamp secrets unlock` and try again.``, and scheduled jobs try again later.
- Writes are encrypted to the store's `.gpg-id` recipients (or `PASSWORD_STORE_KEY`) and replace the entry atomically, under a lock in `$XDG_RUNTIME_DIR/goldman/`, so two goldman processes cannot overwrite each other.
- goldman honours `PASSWORD_STORE_DIR` and `PASSWORD_STORE_GPG_OPTS` like `pass` does.
- Don't print it on a shared screen. To look at it without the tokens, use `goldman link list`.

If the token for an Item is lost, the Item can't be used or removed through goldman: remove it in the Plaid dashboard and link the account again.
