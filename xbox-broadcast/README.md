# perforizon-xbox-broadcast

Makes a Bedrock server show up as a joinable session in the Xbox friends list of one dedicated Microsoft account,
and relays the join handshake to the server. A standalone Windows executable that the Perforizon (Horizon)
server launches as a separate process.

## How a Bedrock friend joins

```
Bedrock client ──(1) Xbox friends list: session with our NetherNetId──> perforizon-xbox-broadcast
Bedrock client ──(2) WebRTC offer via signal.franchise.minecraft-services.net websocket──> perforizon-xbox-broadcast
perforizon-xbox-broadcast ──(3) POST http://<target>/v1/join/<id>  (application/sdp)──> Geyser Standalone
Geyser Standalone ──(4) SDP answer──> perforizon-xbox-broadcast ──(5) answer via the websocket──> Bedrock client
Bedrock client <════ (6) WebRTC / ICE, directly ════> Geyser Standalone ──Java protocol, loopback──> Horizon
```

This program only does 1 to 5. **Geyser Standalone terminates WebRTC** (step 6); no game traffic passes through
this process and the tool provides no NAT traversal: the candidates in Geyser's answer must be reachable by the
friend (UDP port forwarding, or a LAN). Geyser must serve NetherNet HTTP signaling (`GET /v1/join`,
`POST /v1/join/<id>`) on `target.host:target.port`.

**Use a dedicated alternative Microsoft account, never your main one.** Automating an Xbox account can violate the
Xbox / Minecraft terms of service and the account can be banned or limited. The account must have an Xbox profile
and, if asked, have finished the age verification on xbox.com.

## Origin and licence

This is a Rust port of **MCXboxBroadcast** (https://github.com/MCXboxBroadcast/Broadcaster, GPL-3.0),
translated from its Java code at commit `b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d` (2026-11-16).
The sign-in code also derives from **MinecraftAuth** by RaphiMC (LGPL-3.0, commit
`2cf044972f7803a80d10d26969beb2f1a292e95b`).
The signaling client and the HTTP join relay are ported from **CloudburstMC/Network**, branch `nethernet`
(commit `9fa29ab411571fd0b0b75ab74c7fe76ac40a8e80`) and MCXboxBroadcast's `HttpRelaySignaling`.

The whole work is licensed **GPL-3.0-only** (see `LICENSE`). It is a separate program in the
Perforizon repository, and its executable is in the Windows package. If you pass the executable to someone, pass
this source with it. Copyright notices of the upstream projects are kept in the source file headers.

### Apache-2.0 notice (CloudburstMC/Network)

`src/nethernet.rs`, `src/signaling.rs` and `src/relay.rs` contain code ported from CloudburstMC/Network
(https://github.com/CloudburstMC/Network, branch `nethernet`), Copyright 2026 CloudburstMC, licensed under the
Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0; a copy is in `LICENSES/Apache-2.0.txt`).
Ported: `NetherNetConstants` (signal types and framing, Xbox RPC method names), `NetherNetXboxRpcSignaling` and
`AbstractNetherNetXboxSignaling` (websocket endpoint and headers, JSON-RPC framing, keepalive, TURN auth,
message acknowledgement), `IceServerInfo` (TURN server parsing), `PongData` (status document) and
`NetherNetHTTPClientSignaling` (probe and join requests). Changes: translated from Java/Netty to synchronous Rust
over `tungstenite` and `ureq`; no WebRTC. Apache-2.0 is compatible with GPL-3.0, the combination is GPL-3.0-only.

### CONTRIBUTORS-UPSTREAM

Names as they appear in the git history of the upstream repositories (no addresses kept).

- **MCXboxBroadcast** (GPL-3.0): rtm516 (almost all of it), Tim203, Kas-tle, na4ma4, chris (onebeastchris),
  Zaemon, SilverServerT, Saturn, RK_01 (RaphiMC), PizzaThatCodes, Pierpaolo Coletta, Marc Simon, Konicai, Dingsel,
  Daniel Norris, Clement Raynaud, Brian. Authors of the files that were ported: `core/*` (rtm516 and the people
  named in the source headers), `HttpRelaySignaling` (rtm516).
- **CloudburstMC/Network** `nethernet` branch (Apache-2.0), authors of the ported files: irrld (most of it),
  rtm516, Kas-tle, Joshua Castle, SendableMetatype. Other contributors of the repository history: SupremeMortal,
  Alemiz (Alemiz112), Zed Spencer-Milnes, Zulu Ziax (Zulu), Owen Howard, Metehan Gezer, PetteriM1 (Petteri),
  chris, Shane Freeder, CreeperFace, onebeastchris, joserobjr, bundabrg, bex, Valaphee (The Meerkat), Tommaso,
  Szymon Kliniewski, Sensei Tarzan, PanSzelescik, Omniac, LT_Name.
- **MinecraftAuth** (LGPL-3.0): RaphiMC, RK_01, 3arthqu4ke, dima_dencep, Kas-tle, Joshua Castle.

See `docs/PORTING.md` for the mapping of files and the deliberate differences.

## Usage

```
perforizon-xbox-broadcast --setup        # device-code sign-in (prints a code and a URL), then exit
perforizon-xbox-broadcast                # publish, start the join relay, keep both alive
perforizon-xbox-broadcast --status       # sign-in and target state as one JSON line, then exit
perforizon-xbox-broadcast --once         # publish one session and exit (no relay: the session is not joinable)
```

Options: `--config <file>`, `--data-dir <dir>`, `--no-stdin-watch`, `--help`, `--version`.

Data directory (default `%LOCALAPPDATA%\perforizon-xbox-broadcast`):

| File | Content |
|---|---|
| `config.toml` | configuration, written with all defaults on first run |
| `auth.json` | **secret**: MSA refresh token, device id, device signing key. Created with an ACL that only gives the current user access (`icacls`). Never logged. |
| `players.json` | last time a player was seen (friend expiry; the relay does not write it, see below) |

Sign-in: the first run (or `--setup`) prints the `signin_required` event and a line on stderr, for example
`To sign in, open https://www.microsoft.com/link and enter the code ABCD1234`. Open the URL with the dedicated
account and type the code. The refresh token is stored and reused; all other tokens are derived from it at start
and renewed five minutes before they expire. If Microsoft revokes the refresh token the program asks again.

Stopping: Ctrl-C, or the parent closing the standard input of the process (disable with `--no-stdin-watch`).
After a network loss, or when the signaling websocket dies, it reconnects with a backoff of 5, 10, 20 ... 300
seconds and republishes the session (as upstream re-creates the session when signaling is lost).

### Contract for a parent process

Standard output is JSON lines, one object per line, each with `ts` (unix seconds) and `event`:

| event | extra fields |
|---|---|
| `starting` | `version`, `mode`, `target` (`host:port`) |
| `signin_required` | `code`, `url`, `expires_in` (the code is not a secret; show it to the owner) |
| `signed_in` | `gamertag`, `xuid` |
| `signaling_target_ok` | `target`, `version`, `protocol` (null when the target answered `/v1/join` without a status document). Once per (re)start of the session; the target speaks NetherNet signaling |
| `signaling_target_unreachable` | `target`, `reason` (not fatal: joins fail with connect error 1 until the target is up) |
| `signaling_connected` | `network_id` (our NetherNetId), `turn_servers` (count), `target` |
| `join_offer_received` | `from_masked` (first and last 2 characters of the client's NetherNet id) |
| `join_answered` | `from_masked` (the SDP answer was sent back) |
| `join_failed` | `from_masked`, `reason` (short text, printable ASCII, max 200 characters; the client gets `CONNECTERROR` code 1 = target unreachable, 6 = target refused the offer) |
| `signaling_disconnected` | `reason` (`stopped` on a normal stop). Only follows `signaling_connected`. The program then reports `session_error` and reconnects |
| `session_published` | `session_id`, `handle_id`, `players`, `max_players`, `version`, `protocol` |
| `session_error` | `reason` (a status line, never a token or a response body of the auth services). Includes "NetherNet signaling did not start" and the version explanation below |
| `friend_added` | `xuid`, `gamertag` |
| `friend_request_sent`, `friend_removed`, `friend_restricted`, `friend_list_full` | `xuid`, `gamertag` |
| `status` | result of `--status`: `has_login`, `signed_in`, `gamertag`, `xuid`, `target` (`reachable` ... from the RakNet ping, plus `signaling`: `{ok, version, protocol}` or `{ok:false, reason}`) |
| `log` | `level` (`debug` only when `debug = true`), `msg` |
| `stopped` | `reason`, `code` |

The log never contains SDP, tokens or full NetherNet ids.

Order at start (run mode): `starting`, `signed_in`, `friend_*`, `signaling_target_ok|unreachable`,
`signaling_connected`, `session_published`. A parent should treat the session as joinable once
`session_published` follows `signaling_connected`, and as not joinable after `signaling_disconnected`.

Exit codes: `0` clean stop, `1` internal error, `2` bad configuration or arguments (the config file is
validated at start; `session_error` explains), `3` sign-in needed or not completed, `4` account cannot be used
(age verification, no Xbox profile, region, child account), `5` `--once` could not publish.

## Configuration (`config.toml`)

All keys are optional.

| Key | Default | Meaning |
|---|---|---|
| `debug` | `false` | write `debug` log lines |
| `target.host` | `"127.0.0.1"` | the server that terminates WebRTC (Geyser Standalone); `target.address` is still read |
| `target.port` | `19132` | its HTTP signaling port (also the RakNet UDP port for the fallback ping) |
| `target.https` | `false` | use `https://` for the signaling endpoint (needs a certificate for `target.host`) |
| `target.query` | `true` | ask the target for MOTD, players and version before each update (`GET /v1/join`, then RakNet ping) |
| `target.ping-timeout-ms` | `1500` | timeout of those status requests (the join requests use 10 s) |
| `signaling.allow-ipv6` | `false` | relay IPv6 ICE candidates; false strips them so players connect over IPv4 |
| `session.update-interval` | `30` | seconds between session updates, minimum 20 |
| `session.host-name` | `"Perforizon"` | fallback host name |
| `session.world-name` | `"Perforizon"` | fallback world name |
| `session.game-mode` | `"Survival"` | `Survival`, `Creative` or `Adventure` |
| `session.players` | `0` | fallback player count (advertised as at least 1) |
| `session.max-players` | `20` | fallback maximum (advertised above the player count) |
| `session.hide-old-sessions` | `true` | after a rotation, hide the closed session (`BroadcastSetting 1`, `invite_only`) |
| `session.minecraft-version` | unset | Bedrock version string advertised and sent to Minecraft services. **No default.** |
| `session.protocol` | unset | Bedrock protocol number advertised. Set both or neither. |
| `session.use-target-version` | `true` | prefer the version and protocol the target reports over the two values above |
| `friends.auto-friend` | `true` | accept incoming friend requests |
| `friends.initial-invite` | `true` | invite each new friend to the session |
| `friends.update-interval` | `60` | seconds between friend request checks, minimum 20 |
| `friends.expiry-enabled` | `false` | unfriend players not seen for `expiry-days`. Keep off: the relay records no sightings |
| `friends.expiry-days` | `15` | inactivity limit |
| `friends.expiry-check` | `1800` | seconds between expiry checks |

### Where the version comes from

There is no built-in version (the earlier default `26.20` was unverified and is gone). `GET /v1/join` on the
target returns a JSON status (`name`, `protocol`, `version`, `level`, `players`, `maxPlayers`, `gameType`, ...)
and that is where `version` and `protocol` are read from; if it is not served the RakNet pong
(`MCPE;motd;protocol;version;...`) is tried. By default the target's values win (`use-target-version`); the
configured pair is the fallback for a target that is down at start. If neither exists the start fails with a
`session_error` that names the two keys (retried with backoff), and a config that cannot work (`use-target-version =
false` or `query = false` without both keys, or only one of the two keys) is rejected with exit code 2. The value
is also sent as `gameVersion` to Minecraft services, so it must be the version the target accepts, not an
arbitrary string. MCXboxBroadcast itself pins the Bedrock 2225 codec (`Bedrock_v2225`); the version string of that
codec comes from a library that is not part of the sources that were ported.

## Build and test

```
cargo build --release
cargo test
```

The Xbox network is not reachable from tests: HTTP, the RTA websocket, the signaling websocket, the clock and the
RakNet ping are traits with fakes, and the tests compare request bodies and frames against the shapes in the Java
source. Real behaviour against Xbox Live and a real Geyser has to be validated by signing in once with `--setup`,
running `--once`, then running the relay with a friend joining.

## What is not verified

- The signaling websocket and the relay were ported from source and tested with fakes only; they have never run
  against `signal.franchise.minecraft-services.net`.
- That the Geyser Standalone build you use serves NetherNet HTTP signaling on its Bedrock port, and which
  option enables it, is not in the sources that were read (Geyser was not read).
- Whether a friend can reach Geyser over WebRTC (ICE through your router) depends on your network.
- The relay does not validate or record the player identity in an offer (upstream does, to keep friends alive);
  Geyser validates it when it accepts the join. Friend expiry therefore stays off.
