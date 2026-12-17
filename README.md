# Create for Horizon

A native Rust port of the **Create** mod (6.0.10) for **Horizon** — bringing rotational kinetics, cogwheels, shafts, water wheels, creative motors, mechanical presses, mechanical mixers, basins, blaze burners, engineer's goggles, placement helpers, and Create recipes directly to Horizon's native mod runtime.

> **Code License:** This project's code is licensed under the **GNU General Public License v3.0** ([LICENSE](LICENSE)).  
> **Asset License Notice (All Rights Reserved):** Original Create textures, models, blockstates, and sounds are **All Rights Reserved** by [The Create Team (`Creators-of-Create/Create`)](https://github.com/Creators-of-Create/Create) and are **NOT distributed in this repository**. You must supply your own legitimately downloaded Create 6.0.10 JAR locally before building (see [Setup & Building](#setup--building)).  
> **Attribution:** Original Create mod design and mechanics by [The Create Team](https://github.com/Creators-of-Create/Create) (code MIT-licensed).

---

## Features

- **Kinetic Network Engine:** Exact rotational speed (RPM) propagation, cogwheel gear ratios (1:2 / 2:1), stress capacity & impact calculations, directional reversal, conflict detection, and over-speed (`> 256 RPM`) breaking with break particles and item drops.
- **Generators & Controls:**
  - **Creative Motor** with interactive 3D Value Box (4 bright white hover corners) and Create's `ValueSettingsScreen` (`-256` to `+256 RPM`, Shift-snap milestones, scroll wheel & drag-release).
  - **Water Wheel & Large Water Wheel** with directional water-flow torque scoring.
  - **Hand Crank** with smooth angular motion and survival exhaustion.
  - **Wrench** rotation & disassembly, plus **Gearbox**, **Clutch**, **Gearshift**, **Flywheel**, and **Rotational Speed Controller**.
- **Processing Machines:**
  - **Mechanical Press** (depot & ground-drop pressing with cubic slam/retract animation and item-crush particles).
  - **Mechanical Mixer + Basin + Blaze Burner** (real animated water/lava/chocolate/honey fluid levels, 3D extruded bobbing ores/ingots, swirling splash particles, coal/blaze-cake heating with flame bursts & real world lighting, and heated recipes like Brass alloying).
- **UI & Building Tools:**
  - **Engineer's Goggles** overlay (`Generator Stats:`, `Kinetic Network Stats:`, `Kinetic Stats:`, `Basin Contents:`).
  - **Placement Helpers** with directional crosshair arrow indicator and translucent amber ghost previews.
  - **Speed-colored rotation indicator arcs** (green / aqua / magenta) on kinetic startup and speed changes.

---

## Setup & Building

Requires Python 3, the **Horizon Launcher** (`nightly-2026-12-20-c666da0` or compatible Horizon native SDK), and the Rust toolchain.

### 1. Import Create Assets Locally (Required Once)

Download **Create 6.0.10 for Minecraft 1.21.1** (`create-1.21.1-6.0.10.jar`) from [Modrinth](https://modrinth.com/mod/create) or [CurseForge](https://www.curseforge.com/minecraft/mc-mods/create), place it inside `create-assets/`, and run:

```bash
python scripts/import_create_assets.py
```

(Or pass a custom path: `python scripts/import_create_assets.py path/to/create-1.21.1-6.0.10.jar`.)  
Both `create-assets/*.jar` and the generated `assets/` directory are gitignored and stay local on your machine.

### 2. Build for Horizon

```bash
horizon-launcher native-build . --instance create --version nightly-2026-12-20-c666da0 --trust-native-code
```

---

## Contributing

Contributions are welcome! Whether you want to port additional Create blocks, improve kinetic/rendering parity, fix bugs, or add recipes, please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request. Never commit files under `assets/` or Create JARs.

## License

Copyright (C) 2026 create-horizon contributors

This program is free software: you can redistribute it and/or modify it under the terms of the **GNU General Public License as published by the Free Software Foundation, version 3**.

See [LICENSE](LICENSE) for the full license text.
