# Secret Drop v1 protocol and threat model

Status: cross-client implementation contract for TMGR #11510. The first release is limited to the **Manager room on the sender's local runner machine**. A managed agent shell may infer its origin from `TMGR_SESSION_ID`; other shells must pass both `--session` and `--machine`. The daemon checks that the named session exists locally before upload and again before publishing. The CLI does not choose a remote machine or session room implicitly.

## Wire contract

The runner saves text or a file with the pinned `https://onetime.aow.space` 1time v3 service. It requests exactly one view and a one-hour lifetime. The only ordinary `chat.v1` message is a safe card:

```json
{
  "v": 1,
  "id": "m_<32 hexadecimal characters>",
  "room": {"kind": "manager", "machine": "mx_<16 hexadecimal characters>"},
  "author": {"kind": "system", "id": "runner", "machine": "mx_<same machine>"},
  "kind": "text",
  "body_md": "One-time secret",
  "secret_drop": {
    "v": 1,
    "content_kind": "text",
    "expires_at_ms": 1790000000000,
    "cap_sha256": "<SHA-256 hex of the exact bearer URL>"
  }
}
```

For files, `content_kind` is `file` and `body_md` is exactly `One-time file`. The card has no attachments, original filename, path, plaintext, URL, reply, decision, poll, or user turn. Clients reject malformed combinations. `expires_at_ms` is an absolute UTC timestamp and is at most one hour after card creation; receivers allow limited clock skew for an offline packet.

The bearer URL is sent only in a separate signed, encrypted chat relay packet with `kind=secret_cap`, a fresh `z_<32 hex>` wire id, and payload:

```json
{
  "v": 1,
  "card_id": "m_<same card id>",
  "room": {"kind": "manager", "machine": "mx_<same machine>"},
  "url": "https://onetime.aow.space/v/#<42 URL-safe characters>",
  "expires_at_ms": 1790000000000
}
```

File URLs use `/f/#`. The URL fragment contains the client decryption key and identifier; it is a bearer capability. It must not enter normal chat history, AsyncStorage, logs, task comments, PRs, push payloads, or clipboard automatically. The CLI prints only the card id and the number of queued owner devices. There is no text positional argument; text comes from piped stdin and files from an explicit path.

## Delivery and receiver binding

The daemon owns the relay engine, sequence numbers and local chat store. The CLI uploads encrypted content, then submits the URL to the daemon over the authenticated local runner socket. The daemon sends a sealed cap to each trusted mobile or desktop owner device before sending the safe card. The card may request a generic notification. No `secret_cap` is sent to terminal or runner devices.

Relay messages are durable in the recipient's server queue until ACK. The recipient ACKs a cap only after durable write to its OS secure vault. An offline phone can therefore receive it on its next poll. Cap and card may arrive in either order, especially on a same-Mac desktop where cards use the local bridge. A cap received first is quarantined with a bounded count and expiry. It is never revealable until the signed sender runner identity, room, card id, expiry, canonical host/path/fragment, content kind and `SHA-256(exact URL)` all match the card. Duplicate wire ids are ignored, and mismatched room, sender or digest is rejected.

The receiver requires explicit user Reveal and fresh local authentication before its native client sends the destructive `POST /api/get` request. Text is shown inside the app; a file is saved through the native save path. Neither client opens a browser with the bearer fragment. Text input is at most 64 KiB UTF-8; file plaintext is at most 10 MiB. Receivers cap network responses before decrypting.

## Error states and limits

`ConsumedOrExpired` means the service says the view is gone. `ReadUncertain` means a timeout, transport failure, or oversized/malformed response occurred after a destructive read could have consumed the view. The UI must not automatically retry an uncertain read; it should ask for a new drop. A wrong key or corrupt payload is also not automatically retried. Upload failure happens before chat publication. A partial cap send leaves only quarantined, unusable caps. A card send failure may still have posted the card to some devices; other devices hold caps until expiry. The daemon's response to the CLI may be uncertain if its local connection drops after publish; the CLI must not blindly resend the same URL.

Trust in a paired device is required at delivery time. **Revoking the device later cannot revoke a bearer capability already delivered**; its one-hour expiry and one-view limit bound that exposure. The service learns ciphertext, duration and view count but never the client decryption fragment. A compromised sender, recipient vault, or unlocked recipient can still disclose the secret. A future explicit burn/revoke API may reduce that window.

Unknown `secret_drop` fields remain ordinary compatible chat data for older readers, but older clients cannot reveal. The sender currently cannot negotiate receiver feature support: it targets every trusted phone and desktop, including old versions that may discard an unknown `secret_cap`. Release must coordinate sender and both receiver implementations, and user-facing availability must wait until the recipient app is upgraded.

## Required verification

| Area | Cases |
| --- | --- |
| Native 1time v3 | Official text/file vectors; benign live save/read/second read; pinned host; redirects refused; file/text size bounds; destructive timeout does not retry |
| Local sender | Managed origin and explicit origin; wrong/missing machine/session rejected before upload; no secret in argv, stdout, stderr, local chat store, or runner log |
| Relay | Trusted phone/Desktop only; forged sender, wrong machine/room, expired/long TTL, duplicate/replay rejected; offline queue survives until vault ACK; sink failure leaves packet unacked |
| Card/cap | Card-first and cap-first delivery, local bridge race, missing card, wrong SHA/expiry/device, bounded orphan quarantine, duplicate card/cap |
| Native UX | Fresh Face ID/Touch ID, one explicit Reveal, consumed/unknown error, text copy, file save, no browser history, card remains after app restart |
| Devices | Same-Mac Desktop and phone; second Mac's Manager room; phone offline during send and online later |

Do not use a real secret in development tests. The live round-trip test uses a harmless dummy, and its URL is never printed.
