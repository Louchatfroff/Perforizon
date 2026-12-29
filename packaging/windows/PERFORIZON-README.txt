Perforizon: a performance-first fork of Horizon (Minecraft Java 26.4.1 in Rust)
==============================================================================

Perforizon is an unofficial fan project, not affiliated with Mojang Studios or
Microsoft. It contains none of Minecraft's code, textures or sounds: you
prepare them from your own copy of Minecraft Java Edition (see PLAY.txt).
World generation is identical to Horizon's: the same seed gives the same world.

Start
  1. Prepare the game files once (PLAY.txt has the details):
       horizon-prepare.exe --prepare --server-jar PATH\TO\server.jar
       horizon-prepare.exe sounds
  2. Run horizon-client.exe. Options: horizon-client.exe --help.

What Perforizon adds
  Friends on Bedrock Edition and an ngrok tunnel, set from the LAN menu or
  from the launcher's Servers page (horizon-server.exe).

Verify your download
  SHA256SUMS lists this folder's files; compare with:
    Get-FileHash horizon-client.exe -Algorithm SHA256

Licence
  GNU GPL, version 3. NOTICE.txt and the LICENSES folder have the details.

Source and releases: https://github.com/Louchatfroff/Perforizon
