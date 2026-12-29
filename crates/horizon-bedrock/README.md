# horizon-bedrock

Lets Bedrock friends join a Horizon world. The crate does not translate Bedrock to Java itself. It runs two
companion programs as separate low-priority processes and gives the host a state machine, a connection log
and diagnostics around them:

- **Geyser Standalone** (MIT, GeyserMC, needs Java 21+) connects to the Horizon server on loopback as a Java
  client. It speaks NetherNet (WebRTC) to Bedrock clients and serves the HTTP signaling endpoint
  (`GET /v1/join`, `POST /v1/join/<id>`, TCP, on the Bedrock port) itself. The crate downloads the jar.
- **`perforizon-xbox-broadcast`** (GPL-3.0, a separate program) publishes the host's Xbox session so friends
  see the world in the friends list, and relays each friend's WebRTC offer from the Xbox signaling service to
  Geyser's HTTP signaling on loopback. The game traffic then flows between the friend and Geyser over UDP, not
  through the broadcaster.

The crate has no dependency on `horizon-client`, no async runtime, only threads and `std::process`.
Dependencies: `serde`, `serde_json`, `sha2`, `base64`, `aes`, `getrandom`, all already in Horizon's lock file.
Off by default (`Config::enabled = false`).

## The GPL boundary: the broadcaster is not part of this crate

`perforizon-xbox-broadcast` is a Rust port of MCXboxBroadcast (GPL-3.0) and is licensed GPL-3.0-only. It lives
in a separate, private repository, is **not shipped in this repository or in Horizon releases**, and this
crate neither links to it nor contains any of its code. The only coupling is arm's-length:

- the process is started from a path the user provides (`Config::xbox_exe`), or found as
  `perforizon-xbox-broadcast(.exe)` next to the game executable, then in `data_dir`;
- the command line `--config <toml> --data-dir <dir>` (plus `--setup` for the sign-in) and the stdin close
  that stops it;
- a TOML file this crate writes, whose key names are the program's own (`debug`, `[target]`, `[session]`,
  `[friends]`);
- JSON lines on its standard output.

The user installs the program themselves and accepts its licence and the Xbox terms-of-service risk (use a
dedicated alternative Microsoft account). If the program is missing, Geyser still runs, the state is
`Degraded` and the diagnosis `XboxBroadcasterMissing` says what to do. This is a description of the design,
not legal advice.

## Public API

`Bridge::new(config, host_callbacks)` (system services) or `Bridge::with_services(...)` (fakes).
`start()`, `stop()` (also on drop), `status()`, `log(n)`, `log_since(ts)`, `diagnose()`, `players()`,
`set_player_ping(java_name, ms)`, `register_floodgate_player(&BedrockData)`, `report_relay_unreachable(bool)`,
`floodgate_key()`, and `xbox_sign_in()` (runs the broadcaster with `--setup`, blocking, for a "sign in" button
while the bridge is stopped; the code and URL appear in `status().xbox_sign_in`). The host passes a
`HostCallbacks` implementation (state changed, player joined or left, log entry); callbacks run on the
bridge's threads outside its lock. Status, log entries, players and diagnoses derive `Serialize` for
`horizon-ctl`.

Other modules: `config` (validation, Geyser `config.yml` and broadcaster `config.toml` text), `identity` (xuid
to UUID, names), `floodgate` (handshake data decoding), `gcm` (AES-128-GCM on the `aes` crate), `events`
(Geyser log line and broadcaster JSON line parsing), `diagnose`, `companion` (Java discovery, Geyser jar
download, broadcaster lookup, supervisor), `secret` (token storage), `fakes`.

## Configuration that matters for NetherNet

| Field | Default | Meaning |
|---|---|---|
| `transport` | `nethernet` | `both` keeps RakNet for LAN-direct joins; then `webrtc_port` must be set to a UDP port other than `bedrock_port` (Geyser refuses to start NetherNet otherwise) |
| `bedrock_bind`, `bedrock_port` | `0.0.0.0`, `19132` | Geyser binds the signaling (TCP) and NetherNet (UDP) here. A loopback address is rejected: Geyser warns NetherNet cannot work on it |
| `webrtc_port` | `0` | UDP port of NetherNet; 0 means the Bedrock port |
| `advertise_addresses` | empty | addresses offered to friends, e.g. a public IP whose UDP port the router forwards here |
| `assisted_joins` | `false` | Geyser's "assisted joins" via the third-party NXS service; switches `signaling.mode` from `builtin` to `hybrid` |
| `xbox_exe` | none | path of the broadcaster; else next to the game exe, else `data_dir` |
| `xbox_minecraft_version`, `xbox_protocol` | none | advertised version, written to the broadcaster's config only when set |

The broadcaster's `[target]` is Geyser's signaling: `127.0.0.1:<bedrock_port>` (or the bind address when it is
a specific one). `query = true` always: the broadcaster reads version and protocol from Geyser's `GET /v1/join` (it rejects a config without them when query is off).

## Broadcaster contract

Command line: `perforizon-xbox-broadcast --config <dir>/config.toml --data-dir <dir>`; `--setup` added for the
sign-in. It is stopped by closing its stdin, killed after `stop_timeout_ms`. Exit codes (its README): 2 and 4
(bad configuration, account cannot be used) are not retried; 3 (sign-in not completed) and others are retried
with the normal backoff.

Events read from stdout (one JSON object per line, `event` plus fields): `signin_required{code,url}` (status
sign-in prompt), `signed_in{gamertag,xuid}`, `session_published{version}`, `session_error{reason}` (an "age
verification" text is recognised), `friend_*`, `log{level,msg}`, `stopped{reason,code}`, `starting`, `status`.
Events for the join relay: `signaling_target_ok`, `signaling_target_unreachable{reason}`, `signaling_connected`,
`signaling_disconnected`, `join_offer_received`, `join_answered`, `join_failed{reason}`. Any text field named `reason`, `error`, `msg` or `message` is used.

Diagnoses added for it: `SignalingUnreachable`, `JoinFailed` (three failed joins in a row), `NatProblem` (two
offers answered, no player ever reached Geyser: Xbox signaling works but UDP between friend and PC does not),
`XboxBroadcasterMissing`, `NetherNetStartFailed` (Geyser "NetherNet will not start" and "Built-in signaling
will not start" lines).

## Verified from sources (read on 2026-12-02)

- Floodgate (MIT) UUID: `new UUID(0, xuid)`; username: prefix plus the first `16 - prefix.len()` characters,
  spaces replaced by `_` (HandshakeDataImpl, Utils).
- Floodgate data: `^Floodgate^` + version char (`'>'` for version 0), base64 IV, `!`, base64 of AES-128-GCM
  ciphertext and tag, 12-byte IV, 128-bit tag, key file = raw 16 bytes; plaintext = 12 NUL-separated fields
  (`BedrockData`); the handshake hostname is NUL-split and the first part with the header is the data.
  The GCM code is checked against NIST test cases 1 to 3, and the decoding against a vector produced by a
  different AES-GCM implementation (Node.js crypto), not by this crate.
- Geyser config (GeyserMC/Geyser master: `GeyserConfig`, `GeyserRemoteConfig`, `ConfigMigrations`,
  `Constants.CONFIG_VERSION = 12`, test resource `v10-signaling.yml`): `bedrock.{address,port,webrtc-port,
  transport (nethernet|both),signaling.{mode (builtin|nxs|hybrid),advertise-addresses,stun-discovery}}`,
  `java.{address,port,auth-type,forward-hostname}`, `motd.*`, `gameplay.*`, `advanced.floodgate-key-file`,
  `advanced.nxs.assisted-joins` (only used in the `nxs` and `hybrid` modes), `enable-metrics`,
  `log-player-ip-addresses`, `debug-mode`, `config-version`. Transport `raknet` no longer exists. Command line:
  `--nogui`, `-c <file>` (GeyserStandaloneBootstrap).
- Geyser `NetherNetServer`: built-in signaling is `NetherNetHTTPServerSignaling` bound to the Bedrock address,
  on TCP port = Bedrock port; a loopback `bedrock.address` logs that no player can connect; with `both`, NetherNet
  and RakNet on the same UDP port is an error ("NetherNet will not start!"). Failure line texts are taken from
  that class.
- Signaling endpoints (CloudburstMC/Network branch nethernet, `NetherNetHTTPServerSignaling`, commit 9fa29ab):
  `GET /v1/join` returns the status JSON, `POST /v1/join/<id>` with an SDP offer returns an `application/sdp`
  answer, refusals are an empty body with a status. MCXboxBroadcast's `HttpRelaySignaling` posts to it.
- Geyser log message templates (GeyserMC/languages `en_US.properties`): started, done, player connected,
  connected to or disconnected from the Java server, outdated Bedrock client or Geyser, Java server unreachable,
  Floodgate key problems, failed to start.
- GeyserMC download API: build metadata at `/v2/projects/geyser/versions/latest/builds/latest` with
  `downloads.standalone.sha256`; file at `.../builds/{build}/downloads/standalone` (checked live).
- Broadcaster config keys, events, exit codes and command line: the private repository's `src/config.rs` and README (commit aa61d2d); the relay posts to `<target.host>:<target.port>` (`/v1/join/<id>`).

## Assumed or unverified

- The join-relay events and their fields are taken from the private broadcaster's README (commit aa61d2d). Nothing
  here has run against the real program or the Xbox network.
- That a downloaded "latest" Geyser build still reads `config-version: 12`. An older jar may reject or migrate it.
- Geyser's minimum Java version of 21 comes from docs/bedrock-friends.md (Geyser setup page), not from the jar.
- `geyser stop` as the graceful stop command on standalone (`GEYSER_STOP_COMMAND`); after the timeout the
  process is killed anyway.
- What `assisted_joins` does for the media path (relay or signaling only) is not verified. Without it,
  friends behind strict NAT or CGNAT cannot connect unless the UDP port is reachable; STUN discovery is Geyser's default.
- The wire positions 5 and 6 of the Floodgate data are exposed as `ui_profile` and `input_mode` as
  Floodgate's `fromString` reads them; its `of` factory appears to swap the two when building, so the meaning
  may be inverted. Treat them as opaque.
- Geyser log line formats were taken from message templates, not from a captured session. The broadcaster is
  never run: all tests use fake spawner, downloader, environment and clock. The real Xbox network is untested.

## Secrets

- Floodgate key: a plain 16-byte file in the data dir; access is limited to the current user with `icacls` on
  Windows (best effort).
- Xbox tokens belong to the broadcaster: its `auth.json` (refresh token, device key) in `<data_dir>/xbox`,
  which it protects with a user-only ACL. The crate stores nothing secret itself beyond paths: when
  `seal_xbox_cache` is on it moves that file into a `SecretStore` after the process exits and puts it back
  before the next start. On Windows the store is DPAPI (current user, `crypt32`, no extra crate); elsewhere a
  file with mode 0600. A crash leaves the plain file until the next clean exit.

## Licences

This crate is under the Functional Source License 1.1 with MIT as the future licence ([LICENSE.md](LICENSE.md),
`FSL-1.1-MIT`). The rest of the repository keeps its own licence, the LGPL-3.0-or-later.

Geyser and Floodgate are MIT; their formats were reimplemented here, with no code copied. The broadcaster is
GPL-3.0 and only run as a separate program installed by the user; see "The GPL boundary" above. Geyser's own
Floodgate documentation and the GeyserMC download terms were not reviewed beyond the API behaviour above.

## Not done

Host integration (LAN screen button, HUD ping, `horizon-ctl` verbs, the Horizon side of Floodgate login),
the optional relay for Java friends, a diagnostics screen, skin and cape handling (done by Geyser and
Floodgate upstream, not by this crate), translations of the diagnosis texts (English defaults plus stable keys
through `DiagCode::key`). The legacy Java broadcaster (MCXboxBroadcast jar) was removed.
