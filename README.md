# City Planner

A [Reborn mod](https://github.com/Galaxies-Reborn/mod-template) of the module kind. It adds **City Planner** to the launcher's Galaxies Reborn menu, with its own panel and footage.

In City Planner you survey an empty Tatooine desert, lay roads, zone residential, commercial and industrial districts, place buildings and run a frontier economy. You can build alone or join a shared realm.

## Install

1. In the launcher, open **Galaxies Reborn** and select **City Planner (Install)**, then **INSTALL**. Or open **SWG settings**, pick **Pre-CU**, switch **City Planner** on and save.
2. The launcher installs it from the Galaxies Reborn mod repository into your Reborn (Bevy) client's game folder.
3. **City Planner** now opens from the Galaxies Reborn menu. Its **City settings** hold the settlement name, map size, creature waves and realm.

To install it directly, paste `https://github.com/Galaxies-Reborn/mod-city-planner.git` under **SWG settings → Advanced → Install a mod from Git**.

## What it contains

- `mod.json`: the module entry. It starts the client's `frontier_city` mode and sets the menu entry and panel text.
- `files/launcher/`: five panel clips with posters, recorded in the client: site survey, roads, districts, buildings and an overview. The launcher plays them in a shuffled order.

There is no executable here. City Planner's code ships with the Reborn client. Its server tools come with the client checkout, or you use a shared realm. This module is what offers City Planner in the launcher.

Run `python validate.py` (Python 3.11 or newer) after changing anything, and bump `version` in `mod.json`.
