# Perforizon server on Pterodactyl

Licence: LGPL-3.0-or-later, as the repository (see `LICENSE`). This folder builds a Docker image of `horizon-server` with optional Bedrock friends and an ngrok tunnel.

## Build the image

Run this on a Linux computer with Docker, in the repository root:

```sh
docker build -f packaging/server/perforizon/Dockerfile -t perforizon-server .
```

For Bedrock friends, add the private Xbox broadcaster (BuildKit):

```sh
docker build --build-context bedrock=/path/to/bedrock-private -f packaging/server/perforizon/Dockerfile -t perforizon-server .
```

Without that folder, the image has no broadcaster and Bedrock friends cannot start.

Put the image where each Wings node can pull it: tag and push it to your own registry, or build it on the node.
Then set the image name in `egg-perforizon.json` (`docker_images`).

## Install on the panel

1. Import `egg-perforizon.json` under Nests.
2. Create a server with this egg. One allocation is enough: Bedrock friends use Xbox, not an extra port.
3. Upload the prepared game files to `resources/` (see `docs/hosting.md`, section 2). Nothing of Mojang's is in the image.
4. Set `HORIZON_EULA` to `true`, then start.

## Settings

| Variable | Use |
|---|---|
| `BEDROCK_FRIENDS` | `true` starts the Bedrock bridge. The Xbox sign-in code shows in the console. |
| `NGROK_ENABLED` | `true` opens an ngrok TCP tunnel. The address shows in the panel status. |
| `NGROK_TOKEN` | Your ngrok authtoken. It is saved in the server folder, not in `server.toml`. |

The other variables work as in `docs/hosting.md`. The first start writes `server.toml`; edit it afterwards.
The panel Stop button sends `stop`, which saves the world first.
