# Perforizon patch notes

## 0.3.0

All the new options are off by default. Card menus, which were off in 0.2.0, are now on by default, and the default GUI scale is 2.

### Performance

- Mods translated to Rust: Meshelium (mesh shader terrain), Greedy Meshing, Gnetum (HUD caching), Tekst (text caching), Ixeris (event thread, direct mouse input) and Async Logger.
- Terrain Layout (Automatic, Compact, Wide): Compact is much faster at 32 chunks. On Windows with Vulkan, Automatic stays on Wide, because players reported corrupt terrain there with the compact layout. Greedy Meshing and Greedy Water also use the compact layout and have the same risk.
- Mesh shaders: 3 to 4.5 times faster at 32 chunks than the first translation. They are slower than the classic path at 12 chunks, and their 1 % lows are lower at 32 chunks. The Auto setting never selects them. The precise auto-tune can, if they win in its test.
- HUD caching (Gnetum) decreases the FPS by 3 to 13 % at 12 chunks on the test computer, and has no clear effect at 32. Text caching, the event thread and the asynchronous log have no clear effect on the FPS there.
- Frame warp and low latency modes (NVIDIA Reflex, AMD Anti-Lag 2). No test in a real window is recorded.
- The shader compiler omits buffer layouts on shader-local types (port of Horizon pull request 31805). Per-quad culling had one such type left, now corrected. No effect on the FPS.

### Interface

- Liquid and Frosted themes, with fixed, changing or album cover colours. The usual theme stays the default.
- The list of pages in the options has a dark plate, so that its text is readable on a bright sky.
- The question for a risky option has a dark plate. The PvP, Bedrock and ngrok texts that were only in English are now also in French.
- The word EDITION of the title picture moves 3 pixels to the right, to match vanilla.

### PvP and HUD

- Overflow Animations, Overflow Particles and Render Tweaks translated to Rust: old animations and positions, one style for each particle type, block fire height, no shading, hidden plants.
- Options that a server can refuse have a [!] mark and ask a question before they turn on.

### Licence

- The programs say their version: 0.3.0. In 0.2.0 they said 0.1.0.
- All the Cargo manifests say GPL-3.0-only, the licence of Perforizon as a whole. The files of Horizon and the translated mods keep their licence and notices.

## 0.2.0

Perforizon is a performance fork of Horizon (Minecraft: Java Edition in Rust). This version is made on Horizon of 2026-12-28, for Minecraft 26.4.1. It replaces version 0.1.0, which was for 26.3.

### Invite your friends

The two functions are off by default.

- **Bedrock friends, from the Xbox friends list.** Perforizon shows your world as a session that your friends on Bedrock can select. Java 21 or later and a second Microsoft account are necessary. The Xbox terms of service may not allow an automated account.
- **Java friends, with no port forwarding.** Open your world to LAN and start the ngrok tunnel. Your friends join with the address that the game shows. A free ngrok account is necessary.

Bedrock skins show in the game. No test with players on different networks is recorded for this version.

### Install

Windows x64: `irm https://raw.githubusercontent.com/Louchatfroff/Perforizon/main/packaging/windows/install-perforizon.ps1 | iex`, or download `Perforizon-windows-x64.zip`. Then prepare the game files from your own copy of Minecraft: Java Edition 26.4.1 with a Java 25 runtime (`PLAY.txt`).

`SHA256SUMS.sig` is the Ed25519 signature of this release. The public key is in `crates/horizon-release-sign/perforizon-keys.txt`.

### Performance

Measured on one computer: RTX 4060 Ti, i5-14600K, default settings, 12 chunks, game window not shown.

| Scene | 1280x720 | 2560x1440 |
|---|---|---|
| Village | 2771 fps | 2301 fps |
| Forest | 2984 fps | 1557 fps |
| Ocean | 3537 fps | 2101 fps |
| Mountain | 3529 fps | 2339 fps |

At 32 chunks and 1280x720, the results are from 620 to 1020 fps. These values are not a comparison with Horizon.

- Precise auto-tune: it tries graphics settings in four scenes and keeps only those that give a gain larger than the measurement noise. The test took 14 minutes with two passes.
- Options, off by default: greedy meshing, GPU culling, entity culling, mesh shaders, low latency modes. On the test computer, they give no gain in the four scenes. In a scene with about 1,050 mobs that are hidden, asynchronous entity culling changes the result from 1034 to 1255 fps.

### Interface

- Card menus and a control center, off by default.
- Media display with synchronized lyrics, off by default.
- YouTube captions through a browser extension, off by default.

### PvP and HUD

- New widgets and animation, particle and world options.
- Combat help options are off by default. A server can ban you for their use. Refer to `docs/pvp.md`.

### Server

- The dedicated server has settings for Bedrock friends and for ngrok.
- A Pterodactyl image and egg are included in the sources.

### Known limits

- Only Windows x64 is packaged.
- The dedicated server does not update itself from this fork.
- Some graphics options of version 0.1.0 (Far LOD, vertex pool, Hi-Z, texture compression, GPU particles, solid distant leaves) are not in this version.

### Licence

Perforizon is released under the GNU GPL, version 3. The files of Horizon keep their licence. Refer to `NOTICE.txt` and to the `LICENSES` folder in the package.

## 0.1.0

First Perforizon build, forked from Horizon (Minecraft Java 26.3 in Rust). World generation is bit-identical.

### Performance
- 20-byte terrain vertex (was 24): 16.7% less vertex memory.
- Greedy meshing, water included (about 80% cheaper water pass in the ocean scene).
- Solid distant leaves (`leafDistance`, default 5 chunks): about a third fewer terrain triangles in forests at render distance 32.
- Tighter occlusion boxes, late sky pass, slimmer terrain vertex shader (about -6% terrain pass), cheaper frame setup.
- CPU spikes: lower-priority worker threads, chunk freeing on its own thread, mesher allocation fixes.
- Optional: `farTerrainDistance` (earlier distant-terrain handoff, off), mesh shaders (off; slower on the GPU we measured).
- New antialiasing modes: SMAA, CMAA2, FSR, plus FXAA/TAA.
- Results against stock: [perforizon-benchmarks.md](perforizon-benchmarks.md).

### Settings
- Optimization Mode: Performance or 100% parity (Advanced Graphics > Auto-tune).
- In-game Auto-tune (`Run Auto-tune...` or `horizon-ctl autotune`): [perforizon-autotune.md](perforizon-autotune.md).
- `horizon-ctl`: `graphics`, `graphics-save`, `perf-mode`, `autotune`, `pvp`, and more fields in `status`.

### PvP
- Latency: hit prediction, crystal and anchor optimizers, elytra stop.
- Visuals: hitboxes, projectile trails, damage flash, crosshair target color, armor/effect/coordinates/direction/ping/combo/reach/item HUDs, explosion countdown, low fire, low shield, small totem, particle filters, toggle sprint/sneak. Options page Horizon > PvP.

### Distribution
- The launcher and the Windows installer target `Louchatfroff/Perforizon` signed releases ([perforizon-install.md](perforizon-install.md)).

### Known gaps
- PvP prediction is untested on a live server.
- Windows only is packaged.

### Optimization wave 2 (opt-in, the auto-tune decides)
All of these are off by default. On the RTX 4060 Ti test machine only Far LOD paid off; the others are correct but showed no gain or were within noise, so the auto-tune keeps them off there. Other GPUs may differ.
- Far LOD (`farLodCoarse`): coarser distant terrain tiles, +26% to +107% fps in mountain, forest and ocean at render distance 32 with the handoff at 10 chunks, but -13% in village; the auto-tune keeps it only when the four-scene score improves. Changes pixels (flatter distant trees); not in 100% parity.
- Vertex pool (`vertexPool`): one big terrain buffer, draw runs 220 to 3; a few percent on this GPU.
- Binary greedy meshing (`binaryGreedy`): sort-free merge, 1.2x to 2.4x faster merge step; total meshing time not measured.
- Hi-Z occlusion (`hizOcclusion`): no gain here (about 10% slower), left off.
- BC7 texture compression (`textureCompression`): atlas 28.2 MB to 7.1 MB, no fps gain, 1% lows 5 to 10% worse here.
- Shadow GPU culling (`shadowIndirect`, shader packs), GPU particles (`gpuParticles`): within noise on the GPU, less CPU with many particles.
- Latency: `presentMode` mailbox and `frameLatency` candidates, input latency counter (`latencyHud`); batched network packets (`netLowLatency`); on-disk pipeline cache (`pipelineCache`).
- Release builds use fat LTO.
- Precise auto-tune (`Run Precise Auto-tune...`, `horizon-ctl autotune --precise`): the benchmark scenes, several passes per candidate, noise-aware keep rule, final validation against the defaults. Slow (tens of minutes); see [perforizon-autotune.md](perforizon-autotune.md).
- `horizon-ctl`: `autotune --precise|--cancel`, `close-world`, `graphics-dump`.
