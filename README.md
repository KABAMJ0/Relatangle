<p align="center">
  <img src="data/icons/io.github.kabamj0.Relatangle.svg" alt="Relatangle icon" width="128" height="128">
</p>

<h1 align="center">Relatangle</h1>

A native **GNOME** UML diagram editor written in **Rust** with **GTK4 + libadwaita**, for Linux and Windows.
It supports all **14 UML 2.5 diagram types**, checks diagrams against UML rules, and
exports to PNG, SVG and PlantUML.

![Relatangle editing a class diagram](docs/screenshots/class-diagram.png)

| Sequence | Activity | State machine |
|---|---|---|
| ![](docs/screenshots/sequence-diagram.png) | ![](docs/screenshots/activity-diagram.png) | ![](docs/screenshots/state-machine.png) |

## Diagram types

| Structure | Behaviour | Interaction |
|---|---|---|
| Class · Object · Package · Component · Composite Structure · Deployment · Profile | Use Case · Activity · State Machine | Sequence · Communication · Interaction Overview · Timing |

Each diagram type has its own element palette and relationship types, using standard UML notation:

- **Class / object:** classes, abstract classes (italic name), interfaces, enumerations, instance specifications (underlined).
  Visibility `+ - # ~`, `{static}` (underlined) and `{abstract}` (italic) features. Association, directed association,
  aggregation ◇, composition ◆, generalization ▷, realization (dashed ▷), dependency and «use», each with multiplicities.
- **Package:** packages with tabs, «import», «access», «merge», containment ⊕.
- **Component / deployment:** components, provided interfaces (ball), required interfaces (socket), ports, artifacts,
  3D nodes, «device», «executionEnvironment», «manifest», «deploy», communication paths.
- **Composite structure:** structured classifiers, parts, ports, connectors, collaborations (dashed ellipse).
- **Profile:** «stereotype» and «metaclass», with extensions drawn as a filled triangle.
- **Use case:** actors, use cases, system boundary, «include», «extend», generalization.
- **Activity:** initial and final nodes, flow final, actions, decision/merge, fork/join, object nodes, pins,
  send signal, accept event, accept time event, swimlanes. Guards are shown as `[condition]`.
- **State machine:** states with `entry/do/exit` activities, composite states, choice, junction, shallow (H) and
  deep (H\*) history, entry and exit points, fork/join, final, terminate.
- **Sequence:** lifelines, actor lifelines, activations, synchronous, asynchronous, reply, create and destroy
  messages (with the ✕ destruction occurrence), self messages, combined fragments (`alt opt loop par break critical …`)
  and `sd` frames.
- **Communication:** links with numbered messages (`1.2: save()`) shown as arrows next to the link.
- **Interaction overview:** interaction uses (`ref`), `sd` frames, decisions, fork/join.
- **Timing:** state lifelines with a time axis.

## UML rule checking

- **While you draw:** a connection that UML doesn't allow is refused or corrected. For example, *generalization from a
  class to an interface* becomes a realization, *actor → actor association* becomes a generalization, and flows into
  an initial node are refused. A notification explains why.
- **Validate (Ctrl+K):** checks the whole diagram, for example:
  generalization cycles · more than one composite owner · decision branches without guards or with duplicate guards ·
  fork/join shape · initial transitions with triggers · several initial pseudostates in one region · unreachable states ·
  replies with no matching call · messages after a lifeline is destroyed or before it is created ·
  activations that aren't on a lifeline · fragment operand counts · duplicate communication sequence numbers ·
  stereotypes that extend nothing · disconnected actors and use cases.
  Click a problem to jump to the element.

## Features

- Drag elements from the sidebar palette or double-click the canvas to add them.
- Drag the **+** handle of a selected element to connect it. Drop on empty space to create and connect a new element.
- Sequence diagrams: drag along a lifeline's dashed line to create a message, and drag messages up or down to reorder them.
- Properties editor (floating card or docked panel) to edit names, stereotypes, attributes, operations, guards, multiplicities, colours, routing and direction.
- Undo and redo, copy, cut, paste and duplicate, box selection, align and distribute, snap to grid, orthogonal or straight connectors.
- **Auto layout** (layered, swimlane-aware), fit-to-window and zoom to selection.
- **Alignment guides**: moving elements snap to the edges and centres of other elements, with guide lines.
- **Minimap** of the whole diagram; click or drag it to jump around.
- **Space + drag** pans (also over elements), **pinch** to zoom on touchpads, **Alt + drag** drags a copy.
- **Copy as image** (`Ctrl+Shift+C`): the selection, or the whole diagram, goes to the clipboard as a 2× PNG.
- **Open Recent** in the main menu.
- Several diagrams per project, in tabs. Projects are stored as readable JSON (`*.uml.json`) and autosaved.
- Export to **PNG** (2×), **SVG** and **PlantUML** (light or dark).
- **Configurable layout** (main menu → Layout…, `Ctrl+,`): sidebar left or right; properties editor as a floating card
  you can drag anywhere or docked left/right; toolbar above or below the canvas; zoom controls in any corner; show or
  hide the element palette, tab bar, status bar, grid, minimap and performance overlay. Saved in `~/.config/relatangle/layout.json`.
- Follows the system light/dark style. Adaptive layout for narrow windows.

## Performance

The canvas uses both the CPU and the GPU:

- **CPU (Cairo):** the diagram is drawn into 512 px tiles, only once per change. Each tile only draws the elements
  that touch it, and empty tiles are skipped.
- **GPU (GTK's renderer, when GPU rendering is on):** every frame it just composites the cached tiles at the current position, plus the grid,
  the minimap and the selection. **Panning never redraws the diagram.**
- While you drag an element, only that element and its connections are redrawn each frame. When zooming, the previous
  tiles are scaled by the GPU until the sharp ones are ready. When an edit is done, only the tiles that the changed
  elements touched (old and new position) are redrawn, not the whole view. Tiles around the viewport are pre-rendered when idle,
  and old tiles are dropped so memory stays bounded.

Element sizes are cached and only re-measured when an element's text changes, and changes are detected with a
fast hash, so dragging stays cheap however big the diagram is. Measured with `relatangle --bench <project>`
(CPU time per frame):

| | 600 elements | 3,000 elements |
|---|---|---|
| Old renderer (full redraw every frame) | 64 ms (≈ 16 fps) | 304 ms (≈ 3 fps) |
| Panning | 0.05 ms | 0.29 ms |
| Dragging an element | 0.13 ms | 0.84 ms |
| A newly visible 512 px tile | 1.0 ms | 1.7 ms |
| Minimap refresh after an edit | 1.0 ms | 4.3 ms |

**Power saver** (main menu → *Power Saver (30 fps)*) is **on by default**: the canvas is capped at 30 fps and
nothing is pre-rendered in the background, which is plenty for diagramming and easy on laptop batteries. Turn it
off for full speed: the frame rate then follows your monitor's refresh rate (vsync), so 120/144 Hz screens get
120/144 fps. Turn on **Layout… → Performance overlay** to see fps and render time live.

**GPU rendering** is **off by default**: GTK then draws the window in software with Cairo, which works on every
machine and driver (the tile cache above still does the heavy lifting). Turn on **Layout… → Performance → GPU
rendering** and restart to let GTK draw with OpenGL/Vulkan instead. Setting the `GSK_RENDERER` environment variable
yourself overrides this setting.

## Install on Fedora

### Option 1: build and install from source

```bash
sudo dnf install rust cargo gcc gtk4-devel libadwaita-devel
```

```bash
git clone https://github.com/KABAMJ0/Relatangle && cd Relatangle
```

```bash
./install.sh
```

This installs to `~/.local` (use `sudo PREFIX=/usr/local ./install.sh` for a system-wide install). Relatangle then
appears in GNOME Activities. Remove it with `./install.sh --uninstall`.

### Option 2: build an RPM

```bash
sudo dnf install rpm-build rust cargo gcc gtk4-devel libadwaita-devel desktop-file-utils
```

```bash
./scripts/build-rpm.sh
```

```bash
sudo dnf install ~/rpmbuild/RPMS/x86_64/relatangle-*.rpm
```

GitHub Actions also builds the RPM in a Fedora container on every push (see the workflow artifacts). For tags
named `v*`, the RPM is attached to the GitHub release.

Requires GTK ≥ 4.12 and libadwaita ≥ 1.5 (Fedora 40 or newer).

## Install on Windows

Relatangle runs on Windows with the same GTK4 + libadwaita interface. It is built with
[MSYS2](https://www.msys2.org), which provides Rust, GTK4 and libadwaita for Windows.

> Windows support is new and has had little testing so far. Please open an issue if something doesn't work.

**Easiest: the portable zip.** Download `Relatangle-<version>-windows-x64.zip` from the
[latest release](https://github.com/KABAMJ0/Relatangle/releases/latest), unzip it anywhere and run
`Relatangle\bin\relatangle.exe`. Nothing to install; everything GTK needs is inside the folder.

To build it yourself instead:

**1. Install MSYS2** from [msys2.org](https://www.msys2.org), then open the **MSYS2 UCRT64** terminal from the Start
menu. It has to be *UCRT64*, not the plain "MSYS2 MSYS" terminal. All commands below go in that terminal.

**2. Install the build tools and libraries:**

```bash
pacman -S --needed git mingw-w64-ucrt-x86_64-rust mingw-w64-ucrt-x86_64-gcc mingw-w64-ucrt-x86_64-pkgconf mingw-w64-ucrt-x86_64-gtk4 mingw-w64-ucrt-x86_64-libadwaita mingw-w64-ucrt-x86_64-librsvg mingw-w64-ucrt-x86_64-adwaita-icon-theme
```

**3. Get the code and build it** (the first build takes a few minutes):

```bash
git clone https://github.com/KABAMJ0/Relatangle && cd Relatangle
```

```bash
cargo build --release
```

**4. Run it** from the same terminal:

```bash
./target/release/relatangle.exe
```

The program is at `target\release\relatangle.exe` inside the project folder, by default
`C:\msys64\home\<your-username>\Relatangle`. Started from Explorer or PowerShell it can't find the GTK DLLs; use
step 5 for a version you can double-click.

**5. Make a standalone folder** (optional) that runs without MSYS2, so you can double-click it, copy it to another
PC or zip it up:

```bash
packaging/windows/bundle.sh /ucrt64 target/release/relatangle.exe
```

This creates `dist\Relatangle\` with the program, the DLLs it needs, icons and an example project. Start it with
`dist\Relatangle\bin\relatangle.exe` (right-click → *Send to → Desktop* for a shortcut).

Settings and autosave are stored in `%LOCALAPPDATA%\relatangle`.

## Command line

```bash
relatangle project.uml.json
```

```bash
relatangle --export project.uml.json 0 diagram.png
```

```bash
relatangle --export-examples ./out
```

`--export` writes diagram number *N* (counting from 0) to `.png`, `.svg` or `.puml`; add `--light` for a light background.
`--export-examples` renders an example of every diagram type. [`docs/all-diagrams.uml.json`](docs/all-diagrams.uml.json)
is a ready-made project containing all 14.

## Keyboard shortcuts

| Keys | Action |
|---|---|
| Ctrl+N / Ctrl+Shift+N | New diagram / new project |
| Ctrl+O / Ctrl+S / Ctrl+Shift+S | Open / save / save as |
| Ctrl+Z / Ctrl+Shift+Z | Undo / redo |
| Ctrl+C / X / V / D / A | Copy / cut / paste / duplicate / select all |
| Delete | Delete selection |
| R | Toggle relationship mode |
| Ctrl+L | Auto layout |
| Ctrl+K | Check UML rules |
| Ctrl+U | PlantUML source |
| Ctrl+E | Export PNG |
| Ctrl+0 / Ctrl+1 / Ctrl+2 | Fit / 100% / zoom to selection |
| Ctrl+scroll / pinch | Zoom |
| Space + drag, middle drag | Pan |
| Alt + drag | Drag a copy |
| Ctrl+Shift+C | Copy selection or diagram as image |
| F2 | Edit the selected element |
| F9 | Toggle sidebar |
| Ctrl+, | Layout preferences |

## All examples

| | | |
|---|---|---|
| ![](docs/screenshots/example-01-class-diagram.png) | ![](docs/screenshots/example-02-object-diagram.png) | ![](docs/screenshots/example-03-package-diagram.png) |
| ![](docs/screenshots/example-04-component-diagram.png) | ![](docs/screenshots/example-05-composite-structure.png) | ![](docs/screenshots/example-06-deployment-diagram.png) |
| ![](docs/screenshots/example-07-profile-diagram.png) | ![](docs/screenshots/example-08-use-case-diagram.png) | ![](docs/screenshots/example-09-activity-diagram.png) |
| ![](docs/screenshots/example-10-state-machine.png) | ![](docs/screenshots/example-11-sequence-diagram.png) | ![](docs/screenshots/example-12-communication-diagram.png) |
| ![](docs/screenshots/example-13-interaction-overview.png) | ![](docs/screenshots/example-14-timing-diagram.png) | |

## Project layout

```
src/main.rs       entry point, command-line export
src/model.rs      element, relationship and diagram types (serde)
src/render.rs     Cairo/Pango drawing of every UML shape, hit testing
src/validate.rs   UML well-formedness rules (with unit tests)
src/layout.rs     automatic layered layout
src/puml.rs       PlantUML generation
src/examples.rs   sample content for each diagram type
src/ui.rs         GTK4 / libadwaita user interface
src/canvas.rs     GPU-composited canvas widget, tile cache, frame stats
src/prefs.rs      saved window layout settings
build.rs          embeds the icon into the Windows .exe
packaging/        RPM spec, Windows bundling script and icon
```

## License

MIT
