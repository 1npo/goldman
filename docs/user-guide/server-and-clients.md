# Server and clients

Part of the [goldman user guide](../USER_GUIDE.md).

- [Set up the server](#set-up-the-server)
- [Give each device a token](#give-each-device-a-token)
- [Connect a client](#connect-a-client)
- [Switch servers or replace the token](#switch-servers-or-replace-the-token)
- [Check the connection](#check-the-connection)
- [Manage device tokens](#manage-device-tokens)
- [Disconnect a device](#disconnect-a-device)

## Set up the server

On the machine that will hold your data:

1. [Install goldman](../USER_GUIDE.md#installation).
2. Write `~/.config/goldman/config.toml` with what you need, such as the Plaid environment and the `[email]` section (see [Example config.toml](configuration.md#example-configtoml)). It holds no secret values.
3. Name the `pass` entries that hold your secrets in `[secrets]` (see [Secrets](configuration.md#secrets)):

   ```toml
   [secrets]
   plaid-client-id = "pass:plaid/client_id"
   plaid-secret = "pass:plaid/secret_sandbox"
   smtp-password = "pass:proton-bridge-smtp"
   typesafe-api-key = "pass:typesafe-api"
   ```

4. Start the server. To try it, run it in a terminal:

   ```sh
   goldman server
   ```

   ```text
   goldman server listening on https://0.0.0.0:24443
   Certificate fingerprint (SHA-256): 3f9c0a…
   (goldman server fingerprint prints it again.)
   ```

   Press Ctrl-C to stop it. To keep it running, use the systemd unit instead (see [Run it with systemd](running-on-a-server.md#run-it-with-systemd)).

On first start the server makes a self-signed certificate for its name, `localhost`, and its addresses, and keeps it in its data directory.

- **The server never replaces it,** because clients pin its fingerprint: if it can't use what it finds, it doesn't start (see [Troubleshooting](../USER_GUIDE.md#troubleshooting)).
- **Note the fingerprint:** you confirm it when a client connects.

The server also announces itself on the local network (multicast DNS) so clients can find it, unless `[server] bind` is a loopback address.

The server reads `config.toml` when it starts. Restart it after you change the file.

## Give each device a token

On the server, make a token for each machine that will use goldman, the server itself included:

```sh
goldman server token add laptop
```

```text
Token for 'laptop' (shown only once):
9b1e…(64 hex digits)
```

The token is printed once and can't be shown again; the server keeps only a hash of it. Copy it to the device. If you lose it, revoke it and add a new one.

## Connect a client

On each client, run `goldman connect`. Without a URL it looks for servers on the local network for a few seconds:

```sh
goldman connect
```

```text
Looking for goldman servers on the LAN...
Found myserver at https://192.168.1.10:24443
The server at https://192.168.1.10:24443 presents a certificate with this SHA-256 fingerprint:
  3f9c0a…
Check that it matches the one `goldman server fingerprint` prints on the server.
Trust this server? [y/N]: y
Device token (from goldman server token add DEVICE on the server):
(Tab shows or hides what you type)
> ****************************************************************
Connected to https://192.168.1.10:24443 as 'laptop' (server goldman X.Y.Z, API v2).
```

The token shows as `*` while you type or paste it: press Tab to see it, Tab again to hide it, Enter when done, or Ctrl-C to give up. When stdin isn't a terminal (`printf 'y\n%s\n' "$TOKEN" | goldman connect myserver`), connect reads the token as a plain line.

If it finds several servers, it lists them and asks which. If it finds none, or your network doesn't pass multicast DNS, give the address: `goldman connect myserver`, `goldman connect 192.168.1.10:24443`, or `goldman connect https://myserver:24443`. The port defaults to 24443.

`connect` writes the server's URL and fingerprint to `[client]` in `config.toml` (keeping the rest of the file and its comments) and the token to `client-token` beside it, readable only by you. Run it again to switch servers or replace the token.

## Switch servers or replace the token

Once the new connection works, `connect` also deletes the token this machine had before, on the server that issued it, so that no token is left behind.

- Entering the same token again keeps it.
- When that server only moved to a new address (its certificate is the same), the old token is deleted through the new one.
- If the old token can't be deleted (that server is off, say), you are still connected to the new one, and `connect` says why and how to revoke it.

The desktop app shows the same in a **Change servers** dialog, with a button that copies the command.

```text
Error: Unable to delete the token on the goldman vX.Y.Z server at https://192.168.1.10:24443.
Reason: cannot connect
Warning: This device will remain paired on https://192.168.1.10:24443 until you revoke its token.
To revoke the old token
  goldman server token revoke laptop
```

Run the command on the old server. A connection saved by version 0.38 or earlier that hasn't reached its server since has no record of the device's name: the command then ends in `NAME`, and `goldman server token list` is shown before it, to find the name.

On a machine that is both server and client, connect to it by `localhost`:

```sh
goldman server token add myserver
goldman connect https://localhost:24443
```

Every command except `server`, `connect`, `config show`, and `db shell` on the server machine needs the connection. Without one, `goldman ui` opens on [Connect](../USER_GUIDE.md#connect-it), `goldman doctor` reports `FAIL  connection: this machine is not connected to a goldman server (run goldman connect)`, and the others stop with:

```text
error: This machine is not connected to a goldman server. Run goldman connect.
```

The connection trusts only the pinned fingerprint. If the server's certificate changes (you deleted it, or moved the server to a new machine), run `goldman connect` again on every client.

## Check the connection

```sh
goldman doctor
```

`doctor` prints the server's checks, then the client's: `connection` (the URL answers, and with which versions), `device token` (accepted, and as which device), and `versions`. See [`goldman doctor`](reference.md#goldman-doctor).

To list or revoke tokens, see [Manage device tokens](#manage-device-tokens).

## Manage device tokens

On the server:

```sh
goldman server token list
# laptop   2026-12-16 20:19 UTC
# myserver 2026-12-16 20:21 UTC
goldman server token revoke laptop
# Revoked 'laptop'
```

A revoked token stops working at once; the server needn't restart, and a log or event stream the device already has open ends without receiving anything more. A device's next command fails until it gets a new token (`server token add`, then `goldman connect`).

## Disconnect a device

To stop using a server from a machine:

1. Open the desktop app's **System** page and choose **Disconnect** on the **Client** card, or run **Disconnect from the server…** from the command palette.
2. Confirm.
3. Confirm again by typing `disconnect`.

goldman then deletes this machine's token on the server, and only that one, and after that the copy here.

- The app stays on System, shows **Disconnected**, and offers **Connect to a server** with the old address filled in.
- The command line on the same machine shares the connection, so it is disconnected too.
- To connect again, make a new token (`goldman server token add DEVICE` on the server).

If the server can't delete the token (it can't be reached, or it fails), nothing changes and a dialog says why. A token the server no longer accepts counts as deleted.

**Disconnect anyway…**, confirmed the same way, forgets the token on this machine only. The server still holds it, so the dialog shows the commands to run there, each with a button that copies it:

```sh
goldman server token revoke laptop   # ends the old token
goldman server token add laptop      # makes a new one, to connect again
```
