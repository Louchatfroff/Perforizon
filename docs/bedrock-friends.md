# Bedrock friends: design record

Status: research and design; the companion crate exists (section 0). Research date: 2026-12-02. Every fact below has one of three marks:
**verified** (read in a primary source linked next to it), **inferred** (my reading of verified facts) or
**unverified** (could not be checked from here; a spike must settle it). Nothing here was run: no Geyser,
Floodgate or MCXboxBroadcast binary was downloaded or started.

The goal: friends on Minecraft Bedrock (consoles included) join a Java world hosted by a Horizon player, from the
Bedrock friends list, with no port forwarding, off by default, with no cost in frames or load time.

## 0. Implementation status (supersedes sections 1 and 3 where they differ)

The `horizon-bedrock` crate is written (host integration is not, see the crate README). Two changes against the
design below:

- **Geyser is NetherNet only.** The crate writes `bedrock.transport: nethernet` with `bedrock.signaling.mode:
  builtin` (Geyser's own HTTP signaling, `GET /v1/join` and `POST /v1/join/<id>`, TCP on the Bedrock port). The
  `transport: both` setting keeps RakNet for LAN-direct joins and then needs `webrtc_port` set to a UDP port other
  than the Bedrock port. `assisted_joins` switches the mode to `hybrid` (third-party NXS service). Keys come from
  Geyser master, config version 12.
- **The broadcaster is not MCXboxBroadcast's jar.** The Xbox part is `perforizon-xbox-broadcast`, a separate Rust
  program that signs in with a dedicated Microsoft account, publishes the Xbox session and relays each friend's
  WebRTC offer to Geyser's signaling on loopback. The crate launches it with `--config <toml> --data-dir <dir>`
  (and `--setup` for the sign-in), writes its `config.toml`, and reads its JSON-lines events from stdout. The
  Java broadcaster support was removed.

**GPL boundary.** `perforizon-xbox-broadcast` is a port of MCXboxBroadcast and is licensed **GPL-3.0-only**. It is
**not part of this MIT repository and not shipped with Horizon releases**; the crate neither links to it nor
contains any of its code. The player installs it themselves (it is found next to the game executable, in the
bridge's data folder, or at `xbox_exe`) and is responsible for its licence and for the Xbox terms-of-service risk
(use a dedicated alternative Microsoft account). The coupling is a command line, a TOML file and a text stream.
This is a description of the design, not legal advice. Whatever else in this document says "MCXboxBroadcast
Standalone", read it as that program. The NAT facts of section 2 still apply: the broadcaster provides no NAT
traversal, the friend's UDP must reach Geyser.

## 0.1 Host integration status

The game side is wired (off by default; nothing runs, no thread, no allocation per frame, unless turned on).
Nothing of it has run against real Geyser, the broadcaster or a Bedrock client: it compiles and its unit tests pass.

**Turn it on**
- `horizon-bedrock.json` in the game folder: `{"bedrockFriends": true}` plus any field of the crate's `Config`
  (`bedrock_port`, `name_prefix`, `xbox_exe`, `transport`...). The UI button writes the file.
- or `--bedrock-friends` on the command line (before `--dedicated` for a dedicated server), optionally
  `--bedrock-java-port N` to override the Java port Geyser connects to (default: the port the world is open on).

**What works (compiled and unit-tested)**
- Lifecycle: the bridge starts when the world is open to LAN (single player, or `--dedicated`) and stops when LAN
  closes, the port changes, the dedicated server stops, or the game is dropped. Joins and leaves show as chat messages.
- Floodgate login (`lan/bedrock_login.rs`, `lan/conn.rs`): a handshake host longer than 255 characters is read only
  while the bridge is on, only from a loopback peer, and only when the Floodgate data decrypts with the bridge's
  key. The player gets the xuid UUID and the prefixed name and skips online authentication. Anything else falls
  through to the normal login. Tested with a hand-built handshake.
- `horizon-ctl bedrock status|start|stop|log [N]|diag|players|setup` (JSON from the crate's types).
- Open to LAN screen: an "Open to Bedrock friends" button with the state (Off, Waiting for LAN, Starting, Running
  with players, Problem with the first diagnosis title), and a Details screen with the diagnoses and the last 100
  log lines. A pending Xbox sign-in code and URL show there and once in chat.
- Ping: the Java keep-alive round trip of each Bedrock player (Geyser forwards the Bedrock ping through it, with
  `forward_player_ping` on) is fed to `Bridge::set_player_ping`, and the PvP HUD ping panel lists up to four Bedrock
  players. The tab list already shows that same latency, so it needed no hook.

**Untested or open**
- Everything against real Geyser, the broadcaster and the Xbox network; whether Geyser's Hello name and UUID match
  what the login hook derives (the hook ignores them and trusts the decrypted data).
- Whether Geyser's forwarded ping is the Bedrock round trip as assumed.
- Diagnosis texts are the crate's English defaults, translatable through `bedrock.diag.<code>.title|explanation|fix`.
- A game that dies without unwinding leaves the companion processes to their own exit handling.

## 1. Decision

**Companion processes, not a Rust port, because** Geyser is some 100k lines of Java that track Bedrock's protocol
every few weeks (its README lists sixteen Bedrock versions, 26.40 to 26.66, for one Java version), so a Rust
translator would be a second project that is always behind, while Horizon only has to speak plain Java 26.3 to it.

Three pieces, each in its own process:

| Piece | Role | Licence | How we use it |
|---|---|---|---|
| Geyser Standalone | translates Bedrock to Java 26.3, connects to Horizon as an ordinary Java client | MIT | downloaded at the player's request, run as a child process |
| MCXboxBroadcast Standalone | publishes an Xbox Live session so friends see the world in the friends list, and relays the join to Geyser | **GPL-3.0** | downloaded at the player's request, run as a child process; never copied, linked or bundled into MIT code |
| Horizon (new crate plus small core hooks) | supervises both, holds the shared key, accepts Floodgate-style identity, shows state | MIT (Horizon's) | our code |

A clean-room Rust replacement of the Xbox part is a later option (phase 5), not a promise.

Sources: [Geyser README](https://github.com/GeyserMC/Geyser/blob/master/README.md),
[MCXboxBroadcast README](https://github.com/MCXboxBroadcast/Broadcaster/blob/master/README.md).

## 2. Facts that changed the picture (read these first)

1. **Bedrock moved from RakNet to NetherNet.** Mojang's NetherNet is WebRTC data channels; Bedrock 26.60
   (planned 2026-10-27) stops connecting over RakNet. Geyser master now defaults to NetherNet
   (`bedrock.transport: nethernet`) and its generated config no longer has the old `remote` section: it has `java`
   and `bedrock`. Any old guide, and the Geyser wiki page on command-line overrides (it still shows
   `--remote.address`), is partly stale. **Verified**:
   [blog](https://geysermc.org/blog/preparing-for-nethernet),
   [GeyserConfig.java](https://github.com/GeyserMC/Geyser/blob/master/core/src/main/java/org/geysermc/geyser/configuration/GeyserConfig.java).
2. **MCXboxBroadcast now relays NetherNet signaling**, not RakNet addresses: it receives the friend's WebRTC offer
   through Xbox's signaling, forwards it to the target's HTTP signaling (Geyser's built-in signaling, TCP), and
   sends the answer back. The game traffic then goes peer to peer over UDP, not through the broadcaster.
   **Verified** from its source
   ([HttpRelaySignaling.java](https://github.com/MCXboxBroadcast/Broadcaster/blob/master/core/src/main/java/com/rtm516/mcxboxbroadcast/core/nethernet/HttpRelaySignaling.java)).
   Open issues show it is fragile with NetherNet: friend-list joins failing with `InitialConnection-13`
   ([#402](https://github.com/MCXboxBroadcast/Broadcaster/issues/402)), and a report that NetherNet itself has
   client and server problems ([#405](https://github.com/MCXboxBroadcast/Broadcaster/issues/405)).
3. **"No port forwarding" is plausible but unproven.** The friends-list path needs no inbound TCP: signaling rides
   Xbox (**inferred** from the relay code). But the WebRTC media still needs a UDP path between the friend's
   console and the host's PC. Mojang's guide says the client gathers only UDP host candidates, uses no STUN or
   TURN, and that a host behind NAT must put a server-reflexive candidate in its answer, obtained by STUN
   ([guide](https://mojang.github.io/bedrock-protocol-docs/guides/nether-net-onboarding-guide/)); Geyser has
   `signaling.stun-discovery` (default true) for that. Whether that traverses a given home NAT, and what happens
   behind CGNAT or a symmetric NAT, is **unverified**. Geyser's own setup page tells self-hosters to forward the
   port over TCP and UDP ([setup](https://geysermc.org/wiki/geyser/setup)), which is the direct-IP path, not the
   friends-list path. Geyser also has an external signaling mode with an "assisted joins" option meant for "a NAT
   without port forwarding" ([config](https://github.com/GeyserMC/Geyser/blob/master/core/src/main/java/org/geysermc/geyser/configuration/GeyserConfig.java),
   default endpoint `https://agent.warden.cloud`, a third-party service run by Ziax per the blog); what it does for
   the media path (relay or only signaling) is **unverified**.
4. **Horizon already has most of the server side.** Velocity modern forwarding is implemented
   (`lan/forwarding.rs`, [velocity-forwarding.md](velocity-forwarding.md)) and `docs/hosting.md` already tells
   operators how to whitelist Floodgate's UUID prefix (`whitelist-bypass.txt`). What is missing is the Floodgate
   handshake decode and, for the LAN host, a way to run the companions.

## 3. Components, processes and data flow

```
 Bedrock friend (console, phone, PC)
      |  1. sees "Alice's world" in the friends list           (Xbox Live session, MPSD)
      |  2. WebRTC offer via Xbox signaling (RTA websocket)
      v
 ┌─────────────────────────────┐  Xbox Live (HTTPS/WSS)
 │ MCXboxBroadcast Standalone  │◀─────────────▶ Microsoft / Xbox services      process B (GPL-3.0, java -jar)
 │ cache/cache.json = tokens   │
 └──────────────┬──────────────┘
                | 3. offer relayed over HTTP to 127.0.0.1:<bedrock port>  (loopback, TCP)
                v
 ┌─────────────────────────────┐   4. WebRTC data channel, UDP, friend <-> this PC (not via B)
 │ Geyser Standalone           │◀════════════════════════════════════════ Bedrock friend
 │ java.auth-type: floodgate   │                                           process A (MIT, java -jar)
 │ key.pem (16 bytes)          │
 └──────────────┬──────────────┘
                | 5. Java 26.3 protocol 777, TCP, loopback 127.0.0.1:<lan port>
                |    handshake host field carries ^Floodgate^ data (name, xuid, ping...)
                v
 ┌─────────────────────────────────────────────────────────────┐
 │ Horizon: integrated server (Open to LAN) or --dedicated      │  process C (Horizon)
 │  lan/conn.rs: decrypt, derive name + UUID, admit             │
 │  horizon-bedrock crate: supervisor, key, config, state, log  │  <- low-priority threads
 └─────────────────────────────────────────────────────────────┘
```

Threads in Horizon: one supervisor thread (spawn, read both children's output, restart with backoff, health probe
every few seconds), at low priority via `horizon-threads`. The game loop only reads a small shared state struct
(`Arc<Mutex<State>>` or atomics) when a screen or `horizon-ctl` asks. Nothing on the render or tick path.
Off by default: no thread, no file access, no Java lookup until the player turns it on.

Data flow of a join, in order: friend taps the world, Xbox signaling carries the offer to B, B relays it to A's
HTTP signaling, A answers with ICE candidates, data channel opens (UDP), Bedrock login to A (A validates the
Bedrock login chain, which is Geyser's `validate-bedrock-login`, default true), A opens a Java connection to C
with the Floodgate data, C admits the player.

### Geyser configuration we would generate

All keys **verified** in [GeyserConfig.java](https://github.com/GeyserMC/Geyser/blob/master/core/src/main/java/org/geysermc/geyser/configuration/GeyserConfig.java)
and [GeyserRemoteConfig.java](https://github.com/GeyserMC/Geyser/blob/master/core/src/main/java/org/geysermc/geyser/configuration/GeyserRemoteConfig.java):

| Key | Value we set | Why |
|---|---|---|
| `bedrock.address` | `0.0.0.0` (the default); never `127.0.0.1`, which the NetherNet blog lists as a cause of failed joins | the friend's UDP must reach it |
| `bedrock.port` | `19132` (TCP signaling and UDP) | default |
| `bedrock.transport` | `nethernet` | RakNet ends with Bedrock 26.60 |
| `bedrock.signaling.mode` | `builtin` | the broadcaster relays to it |
| `bedrock.signaling.stun-discovery` | `true` | NAT |
| `java.address`, `java.port` | `127.0.0.1`, the LAN or dedicated port | companion is local |
| `java.auth-type` | `floodgate` | identity, see section 4 |
| `java.forward-hostname` | `false` | not needed |
| `advanced.floodgate-key-file` | `key.pem` (default) | the shared AES key |
| `advanced.java.use-direct-connection` | exists, marked plugin-specific; on Standalone the TCP connection is used | **unverified** whether Standalone honours it |
| `gameplay.forward-player-ping` | `true` | Bedrock ping reaches Horizon (section 8) |
| `motd.passthrough-motd`, `passthrough-player-counts` | `true` (defaults) | the friend sees the world's name and count |
| `enable-metrics` | `false` | the default is `true` (bStats); keep Horizon players' data off third-party stats |
| `log-player-ip-addresses` | `false` | privacy |
| `gameplay.enable-integrated-pack`, `force-resource-packs` | defaults (true) | Geyser's own pack; we have no say on Horizon packs |

Overrides without editing the file: `--section.key=value` on the command line and `GEYSER_<PATH>` environment
variables (`EnvironmentOverrides.java` logs `Config option <path> set from environment variable <KEY>`), plus the
`-DgeyserTransport`, `-DgeyserSignalingMode`, `-DgeyserUdpPort`, `-DgeyserWebrtcPort` properties
([wiki](https://geysermc.org/wiki/geyser/geyser-command-line-arguments-and-system-properties/)). Writing a
`config.yml` of our own in a private folder is more robust than relying on override syntax whose docs are stale.

## 4. Identity scheme

**Verified** against Floodgate's MIT sources:
[FloodgateCipher](https://github.com/GeyserMC/Geyser/blob/master/common/src/main/java/org/geysermc/floodgate/crypto/FloodgateCipher.java),
[AesCipher](https://github.com/GeyserMC/Geyser/blob/master/common/src/main/java/org/geysermc/floodgate/crypto/AesCipher.java),
[AesKeyProducer](https://github.com/GeyserMC/Geyser/blob/master/common/src/main/java/org/geysermc/floodgate/crypto/AesKeyProducer.java),
[BedrockData](https://github.com/GeyserMC/Geyser/blob/master/common/src/main/java/org/geysermc/floodgate/util/BedrockData.java),
[FloodgateHandshakeHandler](https://github.com/GeyserMC/Floodgate/blob/master/core/src/main/java/org/geysermc/floodgate/player/FloodgateHandshakeHandler.java),
[HandshakeDataImpl](https://github.com/GeyserMC/Floodgate/blob/master/core/src/main/java/org/geysermc/floodgate/addon/data/HandshakeDataImpl.java),
[Utils](https://github.com/GeyserMC/Floodgate/blob/master/core/src/main/java/org/geysermc/floodgate/util/Utils.java),
[FloodgateConfig + config.yml](https://github.com/GeyserMC/Floodgate/blob/master/core/src/main/resources/config.yml).

- **Transport.** The Java handshake's host string (`Intention.host`, `StrN<255>` in
  `horizon-protocol/src/packets/handshake.rs`) is split on NUL. The part that starts with `^Floodgate^` followed by
  the version character (`'>'`, that is 0x3E plus version 0) is the encrypted data; the other parts are the real
  hostname. A host with no such part is an ordinary player.
- **Layout of the part.** `^Floodgate^>` + Base64(IV, 12 bytes) + `!` (0x21) + Base64(ciphertext with the 16-byte
  GCM tag appended).
- **Cipher.** AES-128-GCM (`AES/GCM/NoPadding`, 128-bit tag, random 12-byte IV). The key file `key.pem` is the raw
  16 key bytes, read with `Files.readAllBytes` into a `SecretKeySpec`. Despite the old comment about "public" and
  "private" keys, it is one shared symmetric key. Geyser loads it with the same classes
  ([GeyserImpl.java](https://github.com/GeyserMC/Geyser/blob/master/core/src/main/java/org/geysermc/geyser/GeyserImpl.java),
  [FloodgateKeyLoader.java](https://github.com/GeyserMC/Geyser/blob/master/core/src/main/java/org/geysermc/geyser/FloodgateKeyLoader.java))
  and the path is `advanced.floodgate-key-file`, default `key.pem`.
- **Plaintext.** UTF-8 string of exactly 12 fields joined by NUL: version, username, xuid, deviceOs, languageCode,
  two small integers (UI profile and input mode), ip, linked player (`null` or a serialised link), fromProxy
  (`0` or `1`), subscribeId, verifyCode. A different count is refused (`INVALID_DATA_LENGTH`). **Quirk to
  re-check with a real capture:** `BedrockData.of` hands the UI profile and input mode to the constructor in the
  opposite order to the fields' declaration, so the two integers' meanings may be swapped on the wire. The first
  version of Horizon's decoder should read both as opaque integers and not use them.
- **UUID.** `new UUID(0, xuid)` with the xuid read as a decimal `long`: most significant half zero, least
  significant half the xuid. An Xbox xuid looks like `2535...` (16 digits, 0x0009 prefix in the high bits), which
  gives `00000000-0000-0000-0009-xxxxxxxxxxxx`, the prefix `docs/hosting.md` already documents. This is the
  **stable identity**: the same Xbox account always maps to the same UUID, on any server and any Horizon install.
- **Name.** `prefix + username`, cut to `16 - prefix.length` characters, then spaces become `_` when
  `replace-spaces` is true. Floodgate's defaults: prefix `"."`, replace-spaces `true`; a prefix of 16 characters
  or more falls back to `"."`. Horizon's `valid_name` (`lan/conn.rs`) accepts printable ASCII 33..126 only, 1 to 16
  bytes, so `.` is fine but a Bedrock name with a non-ASCII character is not: Floodgate on vanilla servers has
  the same limit, so non-ASCII Gamertags need a rule (replace with `_`, or refuse) that we must choose.
- **Skins, capes, names.** Geyser uploads the Bedrock skin to the GeyserMC global API over a WebSocket
  (`Constants.GLOBAL_API_WS_URI` in `FloodgateSkinUploader.java`); the `subscribeId` and `verifyCode` in the data
  let the server subscribe to the converted skin. The message format and what the server gets (signed Mojang
  textures?) are **unverified**, and it makes Horizon depend on a third-party service. Horizon's own player skins
  are already a separate feature ([cosmetics.md](cosmetics.md)); phase 4 decides.
- **Linking** (Java account to Bedrock account) is Floodgate's own database and a global service: out of scope.

What stops a Java player from claiming to be a Bedrock player: only the key. Horizon must (a) accept Floodgate
data only on a connection from a loopback address, (b) only while the bridge is running, (c) refuse a bad tag or a
bad length (never fall back to the plain name), and (d) log the refusal. There is no timestamp or nonce in the
data, so a captured handshake can be replayed by anything that can sniff loopback: that is a local-malware
problem we do not defend against.

## 5. What changes in Horizon so Geyser can connect

Read from the repo:

- `crates/horizon-client/src/lan/conn.rs`, `serve_connection`: reads the handshake `Intention`
  (`protocol`, `host`, `port`, `intent`), answers STATUS (`serve_status`) and for LOGIN or TRANSFER checks
  `intention.protocol != PROTOCOL_VERSION` (777) then calls `serve_login`.
- `serve_login`: reads `Hello`, checks `valid_name(&hello.name)`, then a three-way match builds `(uuid,
  properties)`: online mode authenticates; **`forwarding_secret` set** (Velocity) replaces name, address, uuid and
  properties from the proxy's signed message; otherwise `offline_uuid(&hello.name)`. Then `try_admit`, then
  `login_and_configure` and `play`.
- LAN host and integrated server are offline (`online: None`, `forwarding_secret: None` in `lan/mod.rs`'s
  defaults); `--dedicated` builds its config in `game/dedicated.rs` (`forwarding_secret(online)` near line 233,
  `whitelist_bypass` near line 444).
- Status: Geyser pings the server for MOTD and counts; the status path already exists.

Changes (all small, none on the hot path):

1. `Shared.config` gains an optional `bedrock_key: Option<[u8; 16]>` beside `forwarding_secret`.
2. In `serve_connection`, when the key is set and the peer is loopback, split `intention.host` on NUL, find the
   `^Floodgate^>` part, decrypt, parse the 12 fields, and keep `(name, uuid)` for `serve_login`.
3. In `serve_login`, a fourth branch next to the forwarding one: with Floodgate data, the profile is
   `(prefixed name, UUID(0, xuid))`, no properties, address from the data's `ip` or the loopback peer. The
   `valid_name(&hello.name)` check must apply to the derived name, not to whatever name Geyser sends in Login
   Start (what Geyser sends there is **unverified**).
4. Host length. `Intention.host` is `StrN<255>`. Floodgate's part for a typical player is about 190 characters
   (12 + 16 + 1 + Base64 of ~110 bytes plaintext + 16 tag), so close to the limit before the real hostname is
   added. Vanilla also reads 255. The decoder must accept a longer host only when the bridge is on, up to a bound
   such as 1024 (**inferred** size; measure with a real capture).
5. `whitelist-bypass.txt` already covers the `00000000-0000-0000-0009-` prefix on dedicated servers. The LAN host
   has no whitelist, so nothing to add.
6. GCM is not in `Cargo.lock` (`aes` is, `aes-gcm` is not; `chacha20poly1305` is, used by `horizon-friends`), so the
   crate adds the audited `aes-gcm` crate. Do not hand-roll GCM.

Does Geyser work against Horizon as a plain Java 26.3 server? Horizon speaks protocol 777 and Geyser's README
lists Java 26.3, so **inferred yes**, but Geyser needs a lot of vanilla server behaviour (commands tree,
registries, chunk formats, entity data). **Unverified until phase 0.**

## 6. Threat model

| Asset | Threat | Mitigation |
|---|---|---|
| Host's Xbox/Microsoft refresh tokens | MCXboxBroadcast keeps them in `./cache/cache.json` of its working directory, plain JSON (`FileStorageManager`, `AuthManager.saveToCache`, **verified**). Anyone who reads that file acts as that account on Xbox Live | working directory under the player's per-user Horizon data folder (not the world folder, not a shared or synced one), owner-only ACL on Windows, never logged, never in crash reports or telemetry, never in a world backup. Recommend a **separate Microsoft account** (the project itself advises an alternative account: "may or may not be against TOS" in its README). The Java login tokens Horizon already stores (`microsoft-account.md`) are a different credential and are **not** reused: whether they could be is unverified and would tie the GPL tool to them |
| Token refresh | expiry, `invalid_grant` | the tool re-runs the device-code flow on its own (`Auth grant expired, clearing cache and re-authenticating...`, **verified** in `AuthManager.java`); Horizon shows the code in its UI and says "sign in again" |
| Shared key `key.pem` | read by a local process | generate 16 random bytes from the OS CSPRNG at first use, owner-only file, rotate on every "Open to Bedrock friends" start (keys live as long as the session; costs nothing) |
| Companion listening ports | Geyser must accept the friend's UDP (and the broadcaster's loopback TCP), so it cannot be loopback-only (blog troubleshooting table: loopback bind breaks NetherNet) | Geyser's Bedrock port reachable from outside by design; the **Java side is loopback only**: Horizon accepts Floodgate data only from loopback and, for the LAN host, we should bind the companion connection to a dedicated loopback listener rather than `0.0.0.0` (today's LAN listener binds `0.0.0.0` unless `config.bind` is set) |
| Rogue local Java programs | any local process can open the LAN port | same as today's LAN; Floodgate-data from non-loopback is refused |
| Supply chain | a swapped Geyser or broadcaster jar | download only from the project's own endpoints over HTTPS, pin SHA-256 from `download.geysermc.org` build metadata (**verified**: the build record has `downloads.standalone.sha256`), show version and hash in the log; the broadcaster's release page has no checksum file that I verified, so pin the GitHub release asset URL and record the hash we saw (**unverified** that GitHub exposes one for this asset) |
| Children outliving Horizon | orphaned Java processes holding the port and the Xbox session | Windows Job Object with kill-on-close for both children; kill and restart on state loss |
| Friend-side abuse | griefing by Bedrock friends | the host already controls who is friended: the broadcaster auto-accepts friend requests (`friend-sync.auto-friend`, default true) and unfriends after 15 days of absence (`expiry`); we ship auto-friend **off** by default so the host adds friends deliberately |
| Telemetry of third parties | bStats (Geyser), the global skin API, Warden if used | off or not used by default; documented |
| Bans | Microsoft may act against an account that emulates a client | in the UI text and the docs; alt account advice |

## 7. Licences

| Project | Licence | Evidence | What we may do | What we must do |
|---|---|---|---|---|
| Geyser (incl. Floodgate's `common` package) | MIT, "Copyright (c) 2019-2026 GeyserMC" | [LICENSE](https://github.com/GeyserMC/Geyser/blob/master/LICENSE) | run it, redistribute it, reimplement the documented format | keep the copyright and permission notice in any copy or substantial portion of its code; add a line to `THIRD_PARTY_NOTICES.md` if we ship or adapt code. A clean-room reimplementation of the Floodgate wire format from section 4 copies no code and needs no notice, but we credit the format |
| Floodgate | MIT, "Copyright (c) 2019-2022 GeyserMC" | [LICENSE](https://github.com/GeyserMC/Floodgate/blob/master/LICENSE) | same | same |
| MCXboxBroadcast | **GPL-3.0** | [GitHub licence record](https://github.com/MCXboxBroadcast/Broadcaster) and its `LICENSE` file (GNU GPL, Version 3, 29 June 2007) | run it as a separate program, with its own process, files and command line; redistribute it unmodified with its source offer | never copy, port or link its code into MIT Horizon (that would make the combination GPL). Our only coupling is the command line, its config file and its console text: process boundary plus arm's-length data exchange, which is my reading of how GPL treats separate programs, **not legal advice** (the GPL FAQ on "aggregate" and "communicates" should be read by whoever signs off). Safest: do not bundle the jar, download it on the player's request from the project's releases |
| FriendConnect (jrcarl624, densellp forks; a JavaScript port of MCXboxBroadcast) | GitHub reports no licence file (`NOASSERTION`, "Other") for both | GitHub API, 2026-12-02 | nothing: no licence means all rights reserved | do not copy or run it as a dependency. It also says it no longer works with current Bedrock (secondary source, **unverified**) |
| Geyser's own dependencies (CloudburstMC Protocol, MCProtocolLib fork, libdatachannel, JVM) | not checked | README lists them | only run them inside the jar | **unverified**; if we ever bundle the jar, read the shaded licences |
| Java runtime for the jars | needs Java 21+ ([setup](https://geysermc.org/wiki/geyser/setup), **verified**) | | detect a system Java; offer a vetted JRE download with consent | do not assume the Minecraft install's runtime is reusable or licensed for it (**unverified**) |
| Xbox Live / Microsoft services | no public terms read | | | MCXboxBroadcast's README says it emulates client features that may be against ToS (**verified** text). A clean-room Rust version is the same risk plus reverse engineering of undocumented services |

## 8. Requirement map

| Requirement | Where | Honest status |
|---|---|---|
| Bedrock to Java translation like Geyser | Geyser (process A) | done by Geyser; Horizon only has to be a good Java server |
| Floodgate-style auth, no Java account, name prefix | phase 2 (core decode) | feasible, section 4 and 5 |
| Skins, capes, names | Geyser converts; delivery to Java clients needs the global skin API or our own path | **phase 4, uncertain**: protocol unverified, third-party dependency |
| Menus, inventories, commands, forms | Geyser | **out of scope for Horizon**: it is Geyser's work and depends on Horizon being vanilla-exact; what is wrong will show up as Geyser bugs or Horizon server gaps, found only with a real Bedrock client |
| Versioned mapping layer | Geyser's own (Bedrock 26.40 to 26.66 for Java 26.3 today) | we pin and display the Geyser build; we do not write mappings. The version table in the diagnostics screen is ours |
| Stable identity Xbox to UUID | section 4 | phase 2, cheap |
| FriendConnect-like Xbox session, consoles, no IP | MCXboxBroadcast (process B) | phase 3; works only if NetherNet and NAT cooperate (section 2 point 3) |
| Host Microsoft/Xbox auth, token stored, auto-renew | broadcaster (device code, `cache.json`) | phase 3; renewal is the tool's. Encrypting the cache at rest is not possible without patching a GPL tool, so we use file ACLs |
| Auto reconnect | supervisor restart with backoff; the broadcaster has its own `restart` and an RTA renewal PR in flight ([#413](https://github.com/MCXboxBroadcast/Broadcaster/pull/413)) | phase 1 and 3 |
| Optional relay for Java friends | existing `horizon-relay` and Play with Friends | already there for Java friends; a TURN-like relay for Bedrock UDP is **not** available (Geyser's `advanced.bedrock.webrtc-proxy-protocol-relays` expects a relay we do not have) |
| Diagnostics: why a friend cannot join | phase 3 | see below |
| Bedrock players' ping in the PvP HUD and latency counter | phase 4, **needs a core hook** | Horizon sees only the loopback keepalive round trip. With `gameplay.forward-player-ping: true` Geyser forwards the Bedrock ping to the server (config text: it "may also cause players to time out more easily"); that it shows up in Horizon's keepalive latency is **inferred**. Else a Geyser extension (MIT, our own small jar) |
| Connection log in UI and horizon-ctl | phase 2 | ring buffer of the supervisor's lines, redacted |
| Button "Open to Bedrock friends", state, player count, horizon-ctl equivalent | phase 2 | core: `lan_screen.rs` and the table in `bin/horizon-ctl/commands.rs` (and regenerate `docs/horizon-ctl-commands.md`); see section 9 |
| No FPS or load impact | threads in section 3 | off by default; no work until enabled; Java children are separate processes |
| Off by default | yes | |
| Windows x64 first | Job Object, `%LOCALAPPDATA%`, Windows ACLs | Linux later |
| Solo world opened to LAN and `--dedicated` | both run the same `lan/conn.rs` | one code path |
| Licences respected before reuse | section 7 | |

### Diagnostics: what can really be told

| Message | Signal | Reliability |
|---|---|---|
| Xbox session expired or signed out | broadcaster logs `Xbox Session expired` text via the Slack-style notification, or `Auth grant expired...`, or `Failed to update session` / `Failed to get/refresh auth token` | log text, **fragile** (not an API); fall back on "process alive but no `Updated session!` for 3 intervals" (default interval 30 s) |
| Not a friend yet, friend-list full | broadcaster says `Successfully authenticated as <gamertag> (<xuid>) with N/1000 friends` (1000 is `Constants.MAX_FRIENDS`) | log text |
| Incompatible Bedrock version | Geyser's supported list is in its README and the broadcaster starts with `for Bedrock <version> (<protocol>)`; a client outside the range is refused by Geyser with a message whose text is **unverified** | we compare the friend's version only if Geyser reports it (extension) |
| NAT type, UDP unreachable | Geyser's `nethernet-debug` logs STUN and signaling steps, and the client shows "no network path"; our own STUN probe can classify the NAT (Horizon already does STUN for Play with Friends, `portmap`/`reach` in `horizon-friends`) | classification is ours and approximate: cone vs symmetric needs two STUN servers |
| Relay unreachable | not applicable to the broadcaster; for Warden, signaling errors in Geyser's log | **unverified** text |
| Geyser down | child exit code, `GET http://127.0.0.1:<port>/v1/join` fails (Mojang's capability check; that Geyser's built-in server answers it is **inferred**) | reliable |

Log lines I could verify (from source, not from a run): MCXboxBroadcast `Starting MCXboxBroadcast Standalone <ver>
for Bedrock <ver> (<protocol>)`, the device-code message `To sign in, use a web browser to open the page
https://www.microsoft.com/link and enter the code XXXXXXXX to authenticate.` (README and `AuthManager.java`),
`Successfully authenticated as ...`, `Waiting for friendship to be processed...`, `Updated session!` (every
`session.update-interval` seconds, can be hidden with `suppress-session-update-message`), `Failed to update session`,
`Failed to ping server`, `Login cancelled`. Geyser's own start, join and leave lines live in the `languages`
submodule, which I could not read, so they are **unverified**; phase 0 must capture them from a run.

## 9. Mod packaging analysis

Horizon's code mods are native mixin bundles compiled into the game by the launcher
([native-mods.md](native-mods.md), first lines: "native code with the player's rights, not sandboxed", built per
instance). Hook points read in `game/native_hooks.rs` and the doc sections named in the task:

| Need | Native mod hook | Verdict |
|---|---|---|
| Start and stop with the world | `native_world_lifecycle`, `native_lifecycle_world_ready/world_closed` (`native_lifecycle.rs`), `native_server_stopping(dedicated)`, `native_server_tick` | **mod can** (and a mod may spawn processes: unsandboxed Rust) |
| `/bedrock` command with subcommands, op level | `native_register_commands(NativeCommand::op("bedrock <action:word>", 3))`, `native_perform_command`, `native_player_command` | **mod can** |
| Tell a player the state, a code, an error | `native_tell`, `native_chat`, `native_net_send_to_player` (channel `mod_id:name`, 30 000 bytes, 32 messages a tick), `native_open_menu` (chest-style menu a stock client shows), `native_sidebar`, `native_tab_list` | **mod can**; a menu is a decent in-game status screen without a core button |
| Data folder for the key, config, logs | `native_data_dir(mod_id)`, `native_built_data` | **mod can** |
| Fetch the jars at build time | `[[post_build]]` (runs a bin of the mod's crate, low priority, in the version folder, `HORIZON_NATIVE_CACHE_DIR` kept across builds) | possible, but a build step that downloads executables is a poor fit; do it at runtime on request |
| Heavy code in a crate | `[[crate]]` can use only registry crates already in Horizon's `Cargo.lock`, cannot depend on `horizon-client` or any path crate; `aes-gcm` is not in the lock | **blocker for a self-contained mod crate**: the Floodgate cipher needs `aes-gcm`; the lock file is the allow list, so it would have to be added to Horizon's lock first (a core change) |
| Accept Floodgate identity at the handshake | no hook: `native_player_login` is heard after name, whitelist, ban and forwarding checks and cannot change the profile | **needs core** (`lan/conn.rs`) |
| Button in the Open to LAN screen | `lan_screen.rs` is core UI, no mod hook for adding a widget there (client render hooks exist but none named for that screen) | **needs core** |
| Bedrock ping in the PvP HUD and tab latency | HUD is core (`game/pvp.rs` reads `t.latency`); the hub's latency source (`lan/hub.rs`) is core | **needs core** |
| `horizon-ctl` commands | command table in `bin/horizon-ctl/commands.rs`, plus generated doc | **needs core**; a mod's own commands are chat commands only |
| LAN host without a mod rebuild | native mods need the launcher's per-instance build, which the average friend-host will not have | **argues for core**; players should not need a compiler toolchain to open the world to Bedrock friends |

Recommendation: the reusable part is a plain crate `horizon-bedrock` (working name) with no dependency on
gameplay, in the style of `horizon-friends` and `horizon-relay` (the crate table in `CLAUDE.md`), so it can be
offered to upstream Horizon as-is. It owns: key and config generation, the Floodgate decoder and name/UUID
derivation, the process supervisor, state, redacted log buffer, download-and-verify. Core gets three small hooks
(handshake branch, LAN screen button, `horizon-ctl bedrock`) plus the ping hook. A mod can later wrap the crate to
add `/bedrock` for people who like mods, but the mod is not the primary packaging.

## 10. Phased plan

**Phase 0, spike (a day, manual, no Horizon code).** Download Geyser Standalone and MCXboxBroadcast Standalone,
run them against a Horizon LAN world in offline auth mode (`java.auth-type: offline`) with one real Bedrock client
on the same LAN, then through the friends list with the host behind a plain home NAT. Answers: does Geyser
play on Horizon at all, which Geyser lines to match, does NetherNet over friends-list work without any forwarding,
what happens with CGNAT. **Everything below is gated on this.** Needs a Bedrock device and a spare Microsoft
account, which I cannot provide.

**Phase 1, the crate (realistic).** `horizon-bedrock`: Floodgate decoder and encoder (test with a vector produced
by an independent tool, e.g. OpenSSL or Python, per `CLAUDE.md` "write tests with signal"), name and UUID rules,
Geyser `config.yml` writer, process supervisor with Job Object and backoff, health probe, redacted log buffer,
download with SHA-256 pinned from the GeyserMC download API
(`https://download.geysermc.org/v2/projects/geyser/versions/latest/builds/latest/downloads/standalone`;
build metadata with sha256 at `.../builds/latest`, **verified**: latest was 2.12.1 build 1317 on 2026-11-30).
`cargo test -p horizon-bedrock --lib` only.

**Phase 2, core hooks (realistic after phase 0).** Handshake branch in `lan/conn.rs`, key in `Shared.config`,
dedicated config (`[bedrock]` in `server.toml`, off by default), `horizon-ctl bedrock open|close|status|log`, the
button in the Open to LAN screen with state and count, strings through `lang`.

**Phase 3, Xbox friends (realistic only if phase 0 passes).** Supervise MCXboxBroadcast, device-code sign-in
screen, token folder and ACL, session health, the diagnostics table. Expect the broadcaster to break when Mojang
changes NetherNet (two open NetherNet issues today).

**Phase 4, polish (uncertain).** Bedrock ping in HUD, skins, a small Geyser extension for events (join, leave, ping,
Bedrock version) if the logs are not enough, a mod wrapper with `/bedrock`.

**Phase 5, clean-room Xbox session (not committed).** Own Rust implementation of session publication and signaling.
Needs reverse engineering of services with no public documentation that I found (Mojang's guide explicitly does
not cover Xbox RPC/MPSD signaling and friends-list joining), a Rust WebRTC stack, and carries the Terms risk
above. Only worth it if the GPL broadcaster is unmaintained or unacceptable.

## 11. Risks and open questions

1. NAT. The headline promise (no forwarding) may fail for CGNAT or symmetric NAT, and nothing in the sources says
   a relay exists for the media path. We should say "usually" in the UI, never "always".
2. NetherNet is new: Mojang's own bug ticket is referenced by the broadcaster's issue (BDS-23108), and Geyser
   builds between 1237 and 1317 are still fixing things. Pin a known-good build, and test on each Geyser update.
3. Both companions are Java: a JRE (21+) is a new prerequisite and a download.
4. The two companions follow their own schedules and Bedrock's version churn (Geyser lists 26.40 to 26.66 today);
   a Bedrock update can lock friends out for days. The diagnostics screen must say so.
5. GPL boundary: acceptable as separate processes in my reading; ask a person with legal authority before
   shipping the broadcaster in an installer.
6. The Floodgate field swap, the Login Start name Geyser sends, the exact handshake length, Geyser's log lines,
   `/v1/join` on Geyser's built-in signaling: all to be captured in phase 0.
7. Account safety. A Microsoft account used for the broadcaster can be rate-limited or banned. Advice: a
   separate account. The broadcaster limits session updates to every 20 s at minimum (Xbox rate limits, its
   config comment).
8. Mapping completeness: Horizon is not vanilla in every detail (it is a rewrite); Geyser assumes vanilla server
   packets. Mismatches will appear as Geyser errors with no Horizon-side symptom.
9. Upstream offer: the crate is independent of Perforizon; the core hooks touch `lan/conn.rs`, which has parity
   harnesses (`lan_e2e`, `dedicated_server`). Those are not run in this task by the owner's rule; the PR must
   run them before it is offered.

## 12. Sources

- Geyser: [repo](https://github.com/GeyserMC/Geyser) ([MIT](https://github.com/GeyserMC/Geyser/blob/master/LICENSE)),
  [setup](https://geysermc.org/wiki/geyser/setup),
  [command line and system properties](https://geysermc.org/wiki/geyser/geyser-command-line-arguments-and-system-properties/),
  [NetherNet blog](https://geysermc.org/blog/preparing-for-nethernet),
  [download API](https://download.geysermc.org/v2/projects/geyser).
- Floodgate: [repo](https://github.com/GeyserMC/Floodgate) ([MIT](https://github.com/GeyserMC/Floodgate/blob/master/LICENSE)),
  shared code in the Geyser repo under `common/src/main/java/org/geysermc/floodgate/`.
- MCXboxBroadcast: [repo](https://github.com/MCXboxBroadcast/Broadcaster) (GPL-3.0), release 165 of 2026-11-16 is the latest I saw
  ([releases](https://github.com/MCXboxBroadcast/Broadcaster/releases)).
- Mojang: [NetherNet onboarding guide](https://mojang.github.io/bedrock-protocol-docs/guides/nether-net-onboarding-guide/).
- FriendConnect: [jrcarl624/FriendConnect](https://github.com/jrcarl624/FriendConnect),
  [densellp/FriendConnect](https://github.com/densellp/FriendConnect).
- Horizon: `crates/horizon-client/src/lan/conn.rs`, `lan/forwarding.rs`, `game/dedicated.rs`,
  `game/native_hooks.rs`, [hosting.md](hosting.md), [play-with-friends.md](play-with-friends.md),
  [native-mods.md](native-mods.md), [velocity-forwarding.md](velocity-forwarding.md).
