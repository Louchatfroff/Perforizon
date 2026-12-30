# Porting notes

Upstream: MCXboxBroadcast, https://github.com/MCXboxBroadcast/Broadcaster, GPL-3.0,
commit `b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d` (2026-11-16).

Libraries whose behaviour was ported with it (read from source, not linked):

- MinecraftAuth (RaphiMC, LGPL-3.0, GPL-3.0 compatible), commit `2cf044972f7803a80d10d26969beb2f1a292e95b`:
  `auth.rs`, `sign.rs`. Notice kept in those file headers.
- CloudburstMC/Network branch `nethernet` (Apache-2.0), commit `9fa29ab411571fd0b0b75ab74c7fe76ac40a8e80`:
  `nethernet.rs`, `signaling.rs`, `relay.rs`. Notice kept in those file headers, in `README.md` and the licence
  text in `LICENSES/Apache-2.0.txt`.

Authors are listed in the file headers and in README.md (CONTRIBUTORS-UPSTREAM), taken from the git history of the
upstream clones.

| Rust | Java origin |
|---|---|
| `auth.rs`, `sign.rs` | `AuthManager`, MinecraftAuth `BedrockAuthManager`, `SignedXblPostRequest`, Msa/Xbl/PlayFab/Minecraft requests |
| `session.rs` | `SessionManagerCore`, `SessionManager`, `SessionInfo`, `ExpandedSessionInfo`, `models/session/*`, `Constants` |
| `rta.rs` | `RtaWebsocketClient` |
| `friends.rs` | `FriendManager`, expiry part of `SessionManager` |
| `config.rs` | `CoreConfig`, `ConfigLoader` (TOML instead of YAML) |
| `nethernet.rs` | Network `NetherNetConstants` (signals, RPC names), `IceServerInfo`, `PongData`, SDP helpers of `HttpRelaySignaling` |
| `signaling.rs` | Network `NetherNetXboxRpcSignaling`, `AbstractNetherNetXboxSignaling` (websocket, JSON-RPC, keepalive, TURN auth) |
| `relay.rs` | MCXboxBroadcast `HttpRelaySignaling` and Network `NetherNetHTTPClientSignaling` (probe and join over HTTP) |
| `raknet.rs` | none (upstream pings through NetherNet HTTP signaling, `PingUtil`); used as the fallback status source |
| `app.rs`, `main.rs`, `util.rs`, `store.rs`, `http.rs` | `StandaloneMain`, `SessionManagerCore.setupNetherNet/checkConnection`, `FileStorageManager`, new process/log protocol |

## The join relay (what was ported)

Upstream `HttpRelaySignaling extends NetherNetXboxRpcSignaling`. The ported behaviour:

1. Websocket `wss://signal.franchise.minecraft-services.net/ws/v1.0/messaging/connect`, headers
   `Authorization: MCToken ...`, `User-Agent: libHttpClient/1.0.0.0`, random `session-id` and `request-id`.
2. JSON-RPC 2.0 text frames. After the handshake: `Signaling_TurnAuth_v1_0` (the answer's `TurnAuthServers` are
   parsed and counted, the relay does not use them), then `System_Ping_v1_0` after 30 s and every 50 s.
3. Incoming `Signaling_ReceiveMessage_v1_0` (single object or batch of `{From, Message, Id}`): the request is
   answered with a null result, each message is acknowledged to its sender with a
   `Signaling_SendClientMessage_v1_0` carrying `Signaling_DeliveryNotification_V1_0`, and a
   `Signaling_WebRtc_v1_0` inner message yields a signal string `<CONNECTREQUEST|CANDIDATEADD|CONNECTERROR>
   <connection id> <payload>` (connection id must be printable ASCII).
4. `CONNECTREQUEST` starts a pending offer (a second one with the same id replaces it); `CANDIDATEADD` appends
   trickled candidates; `CONNECTERROR` cancels. The offer is relayed 500 ms after the last candidate, at the
   latest 3 s after the offer.
5. Relay: `GET <target>/v1/join?id=<connection id>` (probe, failure is connect error 1), then
   `POST <target>/v1/join/<connection id>` with `Content-Type: application/sdp`, the offer with all candidates
   appended (IPv6 candidates stripped unless `signaling.allow-ipv6`), 10 s timeout. A 2xx answer that does not
   start with `v=` counts as a refusal (connect error 6). The answer is sent back as
   `CONNECTRESPONSE <id> <sdp>`, a failure as `CONNECTERROR <id> <1|6>`.

## Deliberate differences from upstream

- Config is TOML. Nothing from `config.yml` is read.
- Only the refresh token, device id and device key are stored (restricted-ACL `auth.json`),
  upstream keeps every token in a plaintext `cache.json`. Short-lived tokens are re-derived.
- The friend add/remove queue waits 30 s when it has leftovers without a `Retry-After`
  (upstream retries immediately and spins on permanent errors).
- Friend expiry is off by default and the relay does not record join sightings. Upstream's `recordJoin`
  validates the player identity token in the offer (Mojang key chain plus the fingerprint signature) before
  writing `lastSeen`; that validation is not ported, and an unverified claim must not keep a friend alive.
- A rotation does not re-check the member count of the new session (prevents recursion).
- No Geyser extension, Slack notifications, gallery/showcase upload or sub-accounts.
- The server info comes from `GET /v1/join` first and a RakNet unconnected ping second.
- The HTTP scheme is fixed by `target.https`. Upstream probes HTTPS first and falls back to plaintext
  (`HttpSignalingSettings.DEFAULT`, scheme AUTO).
- The probe does not send the `version`, `protocol` and `platform` query (`ClientInfo`) that upstream sends with
  its pinned codec; only `id`. The server treats it as an optional hint.
- Threads instead of Netty: one thread owns the websocket, offers are relayed on short-lived worker threads
  (at most 16 at once, more are refused with connect error 6). A websocket that dies is not reconnected
  in place: the relay ends, `signaling_disconnected` is reported and the session loop starts everything again
  with backoff (upstream's `checkConnection` re-creates the session the same way).
- "Player not registered" / `MissingOrExpiredIdentity` errors from the service are logged as warnings (upstream
  only notes them for the client-side failure handler).
- Signaling starts before the session is published and a failure to start it fails the (re)connect, like
  upstream's `createSession`. `--once` publishes without a relay.
- Websocket messages above 1 MiB are refused (upstream aggregates at most 16 KB).

## Version and protocol

Upstream pins `Constants.BEDROCK_CODEC = Bedrock_v2225.CODEC` and advertises that codec's version string and
protocol (2225) everywhere: the session, `gameVersion` of the Minecraft services session and the `ClientInfo` of
its probe. The string of that codec lives in the Cloudburst protocol library, which was not read, so the earlier
default `26.20` was unverified and has been removed. The NetherNet status document (`GET /v1/join`, Network
`PongData`) carries `version` and `protocol`; the builder defaults in Network (`1.26.50`, `2187`) are placeholders
that "a host sets", so the real values are whatever the target (Geyser) is configured to report. This port reads
them from the target (HTTP, then RakNet) and otherwise requires both `session.minecraft-version` and
`session.protocol`; config validation and the start error say so.

## Open

- Run against the real services: websocket auth, delivery notifications and `System_Ping` cadence are
  ported from source and untested live.
- Check which Geyser Standalone build serves NetherNet HTTP signaling and how it is enabled.
- Player identity validation for join sightings (needed only for friend expiry).
