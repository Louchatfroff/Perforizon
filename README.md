<p align="center">
  <img src="docs/media/banner.webp" alt="Perforizon: Horizon, tuned for frame rate and input latency" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Minecraft-Java%2026.4.1-555555" alt="Minecraft Java 26.4.1">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-555555" alt="GPL-3.0 license"></a>
  <a href="https://github.com/Louchatfroff/Perforizon/releases/latest"><img src="https://img.shields.io/github/v/release/Louchatfroff/Perforizon?color=555555" alt="Latest release"></a>
</p>

Perforizon is a performance fork of [Horizon](https://github.com/horizon-rust/horizon), which is Minecraft: Java Edition 26.4.1 written in Rust. It adds two ways to play with your friends, a precise auto-tune, PvP and HUD options, and new menus.

Perforizon is unofficial. It is not affiliated with Mojang, Microsoft or the Horizon team. It does not include Minecraft: your own copy of Minecraft: Java Edition 26.4.1 is necessary.

[Install](#install) | [Play with friends](#play-with-friends) | [Performance](#performance) | [Releases](https://github.com/Louchatfroff/Perforizon/releases) | [Wiki](https://louchatfroff.github.io/Perforizon/)

## Play with friends

Perforizon adds two ways to invite friends. The two are off by default.

- **Bedrock friends, from the Xbox friends list.** Perforizon shows your world as a session in the Xbox friends list, so that a friend on Bedrock can select it. Java 21 or later is necessary, with a second Microsoft account that is not your main account. The Xbox terms of service may not allow an automated account. Game traffic goes directly to your computer over UDP: some networks block it, and then you must forward the port. Refer to [Bedrock friends](docs/bedrock-friends.md).
- **Java friends, with no port forwarding.** Open a world to LAN and start the ngrok tunnel from the world options. Your friends join with the address that the game shows. A free ngrok account and its authtoken are necessary, and ngrok can ask for a card to verify the account. Horizon invite codes also operate without port forwarding when a relay is available. Refer to [Play with Friends](docs/play-with-friends.md).

These functions are new. No test with players on different networks is recorded for this version.

## Install

Windows x64 only. In PowerShell, with no administrator rights:

```powershell
irm https://raw.githubusercontent.com/Louchatfroff/Perforizon/main/packaging/windows/install-perforizon.ps1 | iex
```

The script downloads the latest package, compares it with the `SHA256SUMS` file of the release, and installs it in `%LOCALAPPDATA%\Perforizon`. You can also download the zip file from the [Releases page](https://github.com/Louchatfroff/Perforizon/releases).

Then prepare the game files one time, from your own copy of Minecraft. A Java 25 runtime is necessary. `PLAY.txt` in the folder gives the procedure:

```
horizon-prepare.exe --prepare --server-jar PATH\TO\server.jar
horizon-prepare.exe sounds
```

Refer to [the install guide](docs/perforizon-install.md). To use the original Horizon launcher, refer to [this guide](docs/use-with-horizon-launcher.md).

## Performance

Average frame rate on one computer (RTX 4060 Ti, i5-14600K), version 0.2.0, default settings, 12 chunks, game window not shown:

| Scene | 1280x720 | 2560x1440 |
| --- | ---: | ---: |
| Village | 2771 | 2301 |
| Forest | 2984 | 1557 |
| Ocean | 3537 | 2101 |
| Mountain | 3529 | 2339 |

Version 0.3.0 gives the same results with default settings, in the limits of the measurement noise. At 32 chunks and 1280x720, the results are from 620 to 1020 fps. These values are not a comparison with Horizon. The [comparison of version 0.1.0](docs/perforizon-benchmarks.md) is for the previous code.

- **Precise auto-tune** (Options > Video Settings > Performance): it tries graphics settings in four scenes and keeps only the settings that give a gain larger than the measurement noise. Refer to [the auto-tune guide](docs/perforizon-autotune.md).
- **Options, off by default:** greedy meshing, compact terrain layout, GPU culling, entity culling, mesh shaders, HUD and text caching, event thread, low latency modes and frame warp. Refer to [the graphics options](docs/graphics.md).
- **At long render distances** on Windows, Terrain Layout: Compact is the option with the largest gain on the test computer (+45 to +101 % at 32 chunks). Players reported corrupt terrain with it on Windows with Vulkan, and the cause is not known, so Automatic does not select it there.

## Other functions

- **PvP and HUD:** widgets, animation, particle and world options. The combat help options are off by default, and a server can ban you for their use. Refer to [the PvP guide](docs/pvp.md).
- **Menus:** card menus and a control center, on by default. Liquid and Frosted themes with fixed, changing or album cover colours, off by default.
- **Media:** the track that plays, its controls and synchronized lyrics, off by default. [YouTube captions](docs/youtube-captions.md) use a browser extension.
- **Server:** the dedicated server has settings for Bedrock friends and for ngrok.
- **From Horizon:** worlds, multiplayer, mods and shader packs. Refer to [the Horizon documentation](https://playhorizon.dev/docs/).

## Build from source

Rust, Git, Python 3 and a JDK 25 are necessary.

```sh
cargo build --locked --profile fast -p horizon-perforizon -p horizon-prepare
```

`tools\package_windows.ps1` makes the Windows package. Do not commit the files of Mojang. Read [CONTRIBUTING.md](CONTRIBUTING.md) before you send code.

## Credits and licence

Perforizon is released under the [GNU GPL, version 3](LICENSE). The files of Horizon stay under the GNU LGPL. [Horizon](https://github.com/horizon-rust/horizon) is made by Ludovic Marie and [the Horizon contributors](https://github.com/horizon-rust/horizon/graphs/contributors). The Xbox function is a port of [MCXboxBroadcast](https://github.com/MCXboxBroadcast/Broadcaster). Some options are translations of the mods [Meshelium](https://github.com/ajz811/Meshelium), [Greedy Meshing](https://github.com/programmer1o1/GreedyMeshingMod), [Gnetum](https://github.com/decce6/Gnetum), [Ixeris](https://github.com/decce6/Ixeris), [Async Logger](https://github.com/decce6/asynclogger), [Tekst](https://github.com/Tektonikal/Tekst), [Overflow Animations](https://github.com/Polyfrost/OverflowAnimationsV2), [Overflow Particles](https://github.com/Polyfrost/OverflowParticles) and [Render Tweaks](https://codeberg.org/MicrocontrollersDev/RenderTweaks). Refer to [NOTICE](NOTICE) and to [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Minecraft is a trademark of Mojang Studios and Microsoft.
