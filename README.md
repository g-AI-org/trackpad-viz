# Trackpad Viz

**Real-time GPU-accelerated multi-touch trackpad finger visualizer for Linux and macOS.**

See every finger on your trackpad simultaneously — exact physical position, contact ellipse, approach halo, orientation angle, fading motion trails, and physical clickpad press — rendered natively on your GPU with zero heavy UI toolkits and `0%` idle CPU usage.

<p align="center">
  <img src="assets/demo-5-fingers.webp" alt="Five fingers gliding, rotating, pinching, and clicking on the trackpad in Trackpad Viz" width="840" />
</p>

## Highlights

- **Cross-platform native Rust + GPU**:
  - **Linux**: Native Wayland (`xdg-shell` + server-side decorations) + EGL 1.5 + OpenGL ES 2.0 analytical SDF shaders + direct Linux `evdev` Multi-Touch Protocol B reader (reads all hardware slots passively without grabbing pointer/gestures; enforces hardware GPU acceleration).
  - **macOS**: Native AppKit + OpenGL 3.2 Core (Metal-backed on Apple Silicon, Retina HiDPI aware) + `MultitouchSupport.framework` (no Accessibility permissions or `sudo` required).
- **Maximum canvas, minimal chrome**: No text banners along the edges — only a compact **`?`** button and **Settings** gear on a slim `44 px` rail that automatically switches between **Left** and **Top** based on window aspect ratio to match the trackpad's physical dimensions and maximize visualization area.
- **Atkinson Hyperlegible & `@g-ai/ui` controls**: Ships bundled SIL OFL 1.1 **Atkinson Hyperlegible Next** (Regular & SemiBold) and **Atkinson Hyperlegible Mono** rasterized via pure-Rust `ab_glyph`, with anchored non-modal popovers, paragraph-grid controls, pill switches, segmented choices, per-setting `?` help tooltips, circular reset badges, dark/light themes, and persistent settings.
- **0% idle CPU & opaque rendering**: Blocks cleanly on input/display events when idle; uses opaque GPU surfaces so windows underneath never bleed through translucent finger indicators.

## Interface

<table>
  <tr>
    <td width="56%">
      <img src="assets/preview-settings.png" alt="Anchored Settings panel following g-ai/ui rules" />
      <br />
      <sub>Anchored Settings panel (Atkinson Hyperlegible, paragraph grid, pill switches, segmented choices, top-right reset badges).</sub>
    </td>
    <td width="44%">
      <img src="assets/preview-top-bar.png" alt="Automatic top bar layout on taller windows" />
      <br />
      <sub>Automatic top bar on taller windows to keep the trackpad as large as possible.</sub>
    </td>
  </tr>
</table>

<details>
<summary>Help &amp; diagnostics popover (<code>?</code>)</summary>
<p>
  <img src="assets/preview-help.png" alt="Anchored Help and hardware diagnostics popover" width="720" />
</p>
</details>

## Installation

### Homebrew (macOS & Linux)

```sh
brew install g-ai-org/tools/trackpad-viz
```

Or add the tap once and install by name:

```sh
brew tap g-ai-org/tools
brew install trackpad-viz
```

On **macOS**, this installs **`Trackpad Viz.app`** into `/Applications` (so it appears in Spotlight and your Applications list) and also links the `trackpad-viz` CLI command on your `PATH`.

> **macOS first launch:** Release builds are ad-hoc signed rather than Apple-notarized. If macOS Gatekeeper blocks the first launch, approve it once in **System Settings → Privacy & Security → Open Anyway**.

### Arch Linux (`pacman`)

Install the prebuilt Arch package directly from the latest GitHub release:

```sh
sudo pacman -U https://github.com/g-AI-org/trackpad-viz/releases/latest/download/trackpad-viz-0.1.1-1-x86_64.pkg.tar.zst
```

Or build and install locally from the checked-in `PKGBUILD`:

```sh
git clone https://github.com/g-AI-org/trackpad-viz.git
cd trackpad-viz/packaging/arch
makepkg -si
```

### Cargo / From Source

**macOS**:

```sh
cargo install --git https://github.com/g-AI-org/trackpad-viz.git
```

**Linux** (requires `wayland` and `mesa` / EGL development headers, e.g. `pacman -S wayland mesa` or `apt install pkg-config libwayland-dev libegl1-mesa-dev libgles2-mesa-dev`):

```sh
cargo install --git https://github.com/g-AI-org/trackpad-viz.git
```

> **Linux permissions note:** Reading `/dev/input/event*` requires membership in the `input` group:
> ```sh
> sudo usermod -aG input "$USER"
> ```
> Sign out and back in once for the group change to take effect.

## Usage

```sh
trackpad-viz                        # live hardware trackpad visualization
trackpad-viz --demo                 # seamless 5-finger animated demo
trackpad-viz --device /dev/input/event8   # select a specific Linux evdev node
trackpad-viz --theme light          # start in light theme
trackpad-viz --labels mm            # show live millimeter coordinates on fingers
trackpad-viz --bar top              # pin rail to top (auto | left | top)
trackpad-viz --smoke-test           # run GPU + device self-test and exit
```

### Keyboard Shortcuts

| Key | Action |
| :--- | :--- |
| `?` | Toggle anchored help & hardware diagnostics popover |
| `,` | Toggle anchored Settings panel |
| `T` | Toggle fading motion trails |
| `G` | Toggle physical 10 mm reference grid & crosshairs |
| `C` | Clear trails |
| `D` | Toggle 5-finger demo animation |
| `F` | Toggle fullscreen |
| `Esc` | Close open tooltip / panel, or quit if none open |
| `Q` | Quit |

Settings are automatically saved to `${XDG_CONFIG_HOME:-~/.config}/trackpad-viz/settings.conf`.

## Development

```sh
cargo test
cargo run --release
```

To cross-build an `x86_64-unknown-linux-gnu` release binary from macOS against a target Linux sysroot using Zig, see [scripts/cross-build-linux-from-macos.sh](scripts/cross-build-linux-from-macos.sh).

## License

`trackpad-viz` is licensed under **AGPL-3.0-only** ([LICENSE](LICENSE)).
Bundled **Atkinson Hyperlegible Next** and **Atkinson Hyperlegible Mono** fonts are copyright the Braille Institute of America, Inc. and licensed under **SIL OFL 1.1** ([NOTICE](NOTICE), [assets/fonts/](assets/fonts/)).
