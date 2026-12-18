# Create Assets Drop Folder

This repository does **not** redistribute any Create art assets (textures, models, blockstates, sounds, or language files), because Create's assets are licensed **All Rights Reserved** by The Create Team.

## Setup

1. Download **Create 6.0.10 for Minecraft 1.21.1** (`create-1.21.1-6.0.10.jar`) from the official release page:
   - [Modrinth](https://modrinth.com/mod/create)
   - [CurseForge](https://www.curseforge.com/minecraft/mc-mods/create)
2. Drop the `.jar` file into this `create-assets/` directory (it is gitignored).
3. From the repository root, run:
   ```bash
   python scripts/import_create_assets.py
   ```
   (Or pass a custom path: `python scripts/import_create_assets.py path/to/create-1.21.1-6.0.10.jar`)

This extracts the required assets locally into `assets/` (also gitignored) and generates Horizon's item definitions, spruce water wheel variants, animated Basin fluid surfaces, and 3D extruded Basin item/ore models.
