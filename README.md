# City Planner

A [Reborn mod](https://github.com/Galaxies-Reborn/mod-template) of the module kind. It adds **City Planner** to the launcher's Galaxies Reborn menu, with its own panel and footage.

Choose **Plan a player city** to survey a planet, set a charter boundary and lay out deed-backed structures. Choose **Play Rimward Crossing** for roads, zoning, traffic and the economy simulation.

## Install

1. Install and enable the Galaxies Reborn client and pre-CU era core 0.1.0. Prepare the local pre-CU retail content pack. In the launcher, open **Galaxies Reborn** and select **City Planner (Install)**, then **INSTALL**. Or open **SWG settings**, pick **Pre-CU**, switch **City Planner** on and save.
2. The launcher installs it from the Galaxies Reborn mod repository into your Reborn (Bevy) client's game folder.
3. **City Planner** now opens from the Galaxies Reborn menu. Its **City settings** hold the settlement name, map size, creature waves and realm.

To install it directly, paste `https://github.com/Galaxies-Reborn/mod-city-planner.git` under **SWG settings → Advanced → Install a mod from Git**.

## Build the native add-on

This repository owns the Bevy gameplay plugin in `client/`, the shared simulation and placement rules in `rules/`, and the SpacetimeDB authority in `server/`. The base client forwards the launch to the installed executable. Both use the same local retail content pack.

On Windows, Linux or macOS, check out the Galaxies Reborn Bevy engine at `engine/` (revision `919ba906` or a compatible successor). On Windows a directory junction also works. Building from source requires access to the engine repository. Use its pinned Rust toolchain and install its wasm32-unknown-unknown target.

```powershell
cargo test --locked -p city-planner-rules
python tools/package.py --profile play
python validate.py
```

Install the generated ZIP from `.local/distribution/` in the launcher's City Planner tab. For a manual Linux or macOS installation, run `python3 tools/install_unix.py GAME_ROOT PACKAGE.zip` with Python 3.11 or newer. Use the archive for your CPU and OS. Linux uses the system Vulkan driver. macOS uses the Vulkan loader and MoltenVK. Both Unix platforms use OpenSSL to provision a local realm and keep local player credentials in a private user directory. A configured shared HTTPS realm skips local hosting.

The ZIP carries the native executable, realm module, shaders and startup scripts. The Git mod manifest supplies the launcher panel and footage.
