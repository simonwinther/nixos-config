# Desktop Ring

Rust control utility integrated into the existing NixOS / Home Manager desktop.
The daemon owns monitor layouts; a separate GTK4 + gtk4-layer-shell process renders
an actual annular pie menu from a generic, recursive menu model. No extra audio,
Bluetooth, or desktop policy daemon is installed.

How the ring looks, moves and talks, and how to carry that over to other tools, is in
[dotfiles/desktop-ring/README.md](../dotfiles/desktop-ring/README.md).

## Everyday use

- **Super + R**: open the ring at the pointer. Press again, or click outside, to
  close it from any level. The root shows Displays, Sound, Microphone, Bluetooth,
  NixOS and System with their current state. The line above the ring tells more
  about the selected entry, such as the command it runs, and at the root it names
  the host, release, kernel and uptime.
- **Type `/` to search** every entry of every menu, by name, by what it does or by
  the letters it contains. **Type `,` to try a package** from nixpkgs. Enter takes
  the lit result, Tab moves on, and Escape returns to where the search began.
  Letters and digits are text here, so `Ctrl` with `J` / `K` or `N` / `P` moves.
- **Escape goes back one level** and closes at the root. Backspace, right-click and
  a click in the center do the same. A menu unfolds from the sector that opened it
  and folds back into it.
- **Scroll to change the volume.** At the root this is the sound output; over
  Microphone it is the microphone, and inside Sound or Microphone it is that
  device. `+` / `-` do the same and `M` or a middle-click mutes. The center works
  as a dial. A step is 5%, levels stop at 100%, and changing one unmutes it.
- **Flick**: hold Super + R, move towards a sector and let go of Super. This works
  like a click, so it opens menus and never confirms a shutdown.
- **Keyboard**: each sector shows the number that chooses it. Arrows or `H` `J` `K`
  `L` move towards their direction, Tab goes around, and Enter or Space chooses.
  Holding a key repeats steering and volume, never a choice.
- A new menu ignores the pointer until it moves, and the second half of a
  double-click never counts, so nothing is chosen or confirmed by accident.
- **Displays → Arrange** opens a preview of the connected screens. Click
  **Identify** to show each number on its physical screen for two seconds.
  Drag a tile to snap it to another screen's edge. Drop one tile over the
  center of another of the same logical size to swap their positions.
  The selected tile shows the model, connector, resolution and refresh rate.
  **Reset** undoes the preview edits and **Cancel** returns to the ring.
  **Apply** saves the positions for this set of screens. Every screen must
  be reachable along shared edges. A corner alone does not count.
  **Use automatic** forgets saved positions. A matching fixed profile or the usual
  two-screen laptop layout takes effect again. Without either, the current
  positions remain until the compositor changes them. Escape also returns to the
  ring. Where Arrange is the only choice, Displays opens it directly.
- **Displays → Left / Right / Below** place the laptop beside or below the external
  row. Each one shows a miniature of the result on its own side of the ring. For
  two monitors to the left of the laptop, choose **Right**. Choosing a preset
  replaces a custom arrangement.
- **System** offers Lock, Sleep, Power mode, Log out, Restart and Shut down, using
  the same commands as the desktop's system menu. Log out, Restart and Shut down
  need a second press; Escape or moving away withdraws the first. Restart says so
  when a new kernel or update is waiting for it. Power mode sets the profile of
  power-profiles-daemon where that runs.
- **System → Sleep**: lock the session, then suspend to RAM. Waking requires the
  account password. The action checks logind's current capability and requires
  the running Hypridle service's sleep inhibitor; it refuses an unprotected
  suspend. The existing system menu's Sleep entry uses this same Rust backend.
  The ring closes before any privilege dialog needs keyboard input; authorization
  stays outside the daemon's event loop. Failures produce a desktop notification
  and remain in diagnostic state.
  Real suspend/resume still requires physical acceptance on each host.
- Any level with more than eight entries, including the Bluetooth and audio
  device lists, shows seven of them plus a More sector that opens the rest.
- Active devices / arrangements have an accent icon and a mark on the rim.
  Unavailable audio routes remain visible and disabled. Built-in audio devices are
  named after what is plugged in, such as Speakers, instead of their chip.
- **Bluetooth** lists paired devices with their battery level where they report it.
  Connecting turns Bluetooth on first when it is off.
- Selecting an audio default, laptop arrangement or system action closes the ring
  at once. A failure then arrives as a notification. Volume, mute and Bluetooth
  stay open, with progress and errors shown in the ring.
- **Super + Ctrl + Alt + M**: cycle Left → Right → Below on NixOS laptop hosts.
  The stationary intentionally has no layout cycling or laptop-position menu.
- Existing Super + / display-scale shortcuts now open the control ring. Direct
  scale and persisted internal-display toggles were competing layout writers;
  the legacy display entry point delegates to the manager when enabled. Lid
  events request reevaluation rather than disabling the panel.

## NixOS

The center shows the NixOS logo, whose lambda points at the selected sector. It
turns while `nh` or `rebuild` is rebuilding the system, in whichever terminal that
runs, and the sector shows the elapsed time against how long that usually takes.

- **Rebuild** offers Switch, Test, Boot and Build only through `nh`, on the checkout
  as it is, uncommitted changes included. The first three show what changes and ask
  in their terminal before activating anything. **Update** is the `rebuild` command,
  which wants a clean, published main branch. While a rebuild runs, starting another
  one is not possible.
- **Generations** lists the system's generations with their age, the commit they were
  built from, and their kernel where it differs. Choosing one runs
  `nh os rollback --ask`, which shows the difference and asks first.
- **Packages** searches the names, commands and descriptions of the pinned nixpkgs, so
  `,rg` finds ripgrep. **Run** starts a package once and **Shell** opens a shell with
  it, both without installing it. **Look up** opens its page on search.nixos.org.
- **Updates** shows the age of each flake input. Choosing one updates it in
  `flake.lock`; nothing is built.
- **Clean up** shows how full the disk of the store is and runs `nh clean all --ask`,
  keeping ten generations and everything from the last 14 days.
- **Configuration** opens the checkout in the editor.

Commands open in a floating terminal that shows the command, stays open for reading
and says whether it worked. A notification follows when one took over 15 seconds.
Interactive programs, such as the shell of a package, close their window themselves.

## Command line

| Command | Effect |
| --- | --- |
| `desktop-ring menu [ENTRY]` | Open the ring or one of its menus; the same again closes it |
| `desktop-ring menu /`, `desktop-ring menu ,` | Open a search |
| `desktop-ring list` | Every entry with its address and state |
| `desktop-ring run ENTRY` | Choose an entry, without the second press |
| `desktop-ring status`, `desktop-ring config` | State and effective configuration as JSON |

Addresses are the names on the way to an entry, such as `nixos/generations` or
`system/lock`. Zsh completes them. Any menu can get a key of its own:

```lua
hl.bind("SUPER + G", hl.dsp.exec_cmd("desktop-ring menu nixos/generations"))
```

## Own entries

`desktop.ring.entries` adds commands and menus to the first level. They get an
address and are found by searching like all others.

```nix
desktop.ring.entries = [
  {
    label = "Projects";
    icon = "code";
    entries = [
      {
        label = "Monitor";
        icon = "eye";
        command = [ "btop" ];
        terminal = true;
      }
      {
        label = "Collect garbage";
        icon = "trash";
        command = [ "nix" "store" "gc" ];
        hold = true;
        confirm = true;
      }
    ];
  }
];
```

`icon` is a built-in name (see `ui/src/icons.rs`), a glyph of an installed font or an
SVG path on a 24-pixel grid. `terminal` opens a terminal, `hold` also keeps it open,
and `confirm` asks for a second press. The commands of the NixOS menu can be replaced
through `settings.nix`: `rebuild`, `rollback`, `update`, `clean`, `edit` and the
`suggestions` of the empty package search. `settings.nix.enable = false` removes it.

## Desktop hardware

Physical identities were read from the running stationary and read-only laptop
reference. Connector names below describe the observation, never profile keys.

| Display | Serial | Mode | Desktop role |
| --- | --- | --- | --- |
| Microstep MSI MP273A | PB4HA75503387 | 1920×1080 @ 100 Hz | left, when reconnected |
| AOC 32G2WG3 | 0x00000568 | 1920×1080 @ 165 Hz | middle / left with two displays |
| Ancor Communications Inc VG248 | J5LMQS024117 | 1920×1080 @ 144 Hz | right, transform 3, portrait |

The recorded desktop arrangement is preserved: all top edges at y=0, scale 1.
With three displays the x positions are 0, 1920, 3840. With only the AOC and ASUS
they are 0 and 1920. Subset profiles keep the same order, modes and rotation
when any other display is unplugged, including the portrait ASUS alone.
The portrait display occupies 1080×1920 logical pixels.
The MSI has been reconnected to the stationary on HDMI-A-2. The full three-screen
profile was verified against the live compositor: all native modes, positions,
scales and portrait rotation match the declared layout. At that verification,
the previous bar, workspace overlays and wallpaper surfaces were present on all
three outputs.
Only advertised modes are applied. A missing / incompatible member never causes
an arbitrary different display on the same port to inherit its profile.

## Declarative configuration

- `modules/home/desktop-ring.nix`: service, package, JSON configuration and
  Hyprland bindings. `desktop.ring.enable`, `menuKey`, `cycleKey`, `entries` and
  `settings` are Home Manager options. Module booleans: `monitors`, `laptop`, `audio`,
  `bluetooth`, `power`; `move_streams` defaults false.
- `hosts/<host>/monitor-profiles.json`: fixed named hardware sets. Each role
  has an identity (`make`, `model`, optional `serial` / EDID SHA-256), an explicit
  supported mode, scale, transform and logical x/y coordinates.
- `hosts/<host>/laptop-monitors.json`: optional physical-monitor mode / scale /
  rotation preferences, independent of the selectable laptop position. The
  observed home MSI retains 100 Hz. AI Pioneer identifiers are not fabricated.
- `hosts/<host>/monitors.lua`: only the safe catch-all startup fallback. Do not
  add competing connector-specific rules here. The old monitor-watch service
  has been replaced by `desktop-ring.service`.
- `~/.config/desktop/ring.json` and `ring-bindings.lua`: generated immutable
  configuration, managed by Home Manager.
- `~/.local/state/desktop-ring/preferences.json`: atomic runtime preferences,
  versioned and keyed by a SHA-256 of the connected physical identities. This
  is private user state and is not placed in Git or the Nix store. Preserve it
  when moving an existing laptop installation.
- The theme defaults to the existing desktop palette at menu-open time, read
  from `~/.local/state/desktop/theme/colors.toml`. Set
  `settings.theme.follow_desktop_palette = false` to use declarative
  background / foreground / accent / danger colors instead. The palette's `color1`
  marks failures and confirmations. Built-in icons are drawn outlines, and `icon_font`
  draws the icons of own entries that are given as a glyph.
  Text font (`font`), logical radius and animation duration remain declarative.
  Defaults use Adwaita Sans, a 214-pixel radius and 140 ms transitions; 0 turns
  motion off. Hyprland blurs what is behind the ring through a layer rule in
  `looknfeel.lua`. Animation callbacks stop once all transitions finish.

A laptop with one internal panel and one or more external displays offers
Left / Right / Below unless a fixed profile matches. One external screen
defaults to Below. A new setup with multiple external screens keeps the
existing placement until a layout is chosen. Presets keep the external
screens in left-to-right order, account for rotation and scale, and center
the panel relative to the row. The laptop alone uses its configured scale
(1.2 for lambda).

Arrange works on laptops and stationary PCs with at least two active,
uniquely identifiable screens. Saved positions follow the monitors across
port changes. They override positions in a fixed profile while preserving
its modes, rotations and scales. If a screen's logical size changes, open
Arrange again to save a new layout. No location services are used.

## Cursor consistency

`desktop-settings/.config/desktop/interface.json` declares Adwaita at 24 pixels,
matching the reference laptop's default cursor inheritance. Home Manager owns
cursor assets, default-theme links, GTK settings, X11 resources and session
variables. Generated `desktop/cursor.lua` selects the XCursor backend in Hyprland
because Adwaita ships XCursor assets rather than a Hyprcursor manifest. The
session environment import also forwards cursor theme / search paths to services.
This prevents Hyprland's blue fallback cursor while keeping applications aligned.

## Identity and safety policy

Serial numbers are preferred, placeholder values rejected, and EDID SHA-256
used when no usable serial exists. EDID blocks must have valid checksums.
Connector collisions across GPUs do not produce guessed EDID associations.
Unique assignments are solved across all profile roles. A specific physical
profile wins over a generic model profile; equal matches are rejected. Two
indistinguishable serialless monitors preserve their current arrangement and
cannot overwrite another setup's saved position. Add unique EDIDs if available.

Unknown active displays without a saved layout retain their working settings. Disabled connected
outputs are re-enabled to the right with an advertised mode. Every planned mode,
transform and scale is validated before any write. The manager never emits a
disable rule, so it cannot intentionally turn every connected screen off.
Unchanged rules are skipped; explicit IPC rejection restores the previous
active rules and is not repeatedly retried for the same plan.

## Backends and lifecycle

- Hyprland: direct command socket and event socket; startup, hotplug and config
  reload trigger reconciliation. Hyprland posts each hotplug as a v1 event
  followed by its v2 twin; the twin is skipped, so one hotplug reconciles once.
  A new compositor instance can be rediscovered after EOF. logind
  `PrepareForSleep(false)` triggers reevaluation after resume.
- Audio: one persistent libpulse context connects to PipeWire's existing
  PulseAudio-compatible API. A dedicated Rust worker owns requests; libpulse's
  threaded mainloop delivers replies and subscription events under its lock.
  Discovery, writes and subscriptions launch no external commands. WirePlumber
  remains the policy / persistence owner. The Nix package links libpulseaudio;
  portable builds require libpulse 15 or newer.
  Persistent device properties and node names are separate from temporary node
  indices. Input-monitor loopbacks are excluded. Optional existing application
  stream moves use fresh stream indices; they are off by default.
  Subscription notifications share one pending invalidation, settling for 50 ms
  of quiet with a 250 ms upper bound. A clean cached snapshot skips discovery
  before an action; pending changes, discovery errors, and a disconnected
  subscription require a fresh preflight. Actions always read back state before
  replying, including failures. Mute toggles query the current native mute value
  before writing. Absolute levels, which scrolling sends, are the exception: the
  daemon trusts the server's acknowledgement and leaves the readback to the
  subscription. The ring shows each step at once, keeps a single request in flight
  and skips to the newest level. Its subscription burst joins the readback; changes received
  during discovery remain pending for a follow-up refresh. The native connection
  replaces the previous subscription child and four short-lived `pactl`
  processes per ordinary action.
- Bluetooth: zbus talks directly to BlueZ ObjectManager, Adapter1 and Device1.
  Paired devices only; no background scanning or pairing agent. Signals update
  the model. Battery levels come from BlueZ's Battery1 interface. Connect and
  default-audio selection are separate operations; a
  successful Bluetooth connection does not silently reroute sound. A missing
  adapter is reported without repeatedly trying to activate BlueZ.
- NixOS: generations come from the links in `/nix/var/nix/profiles`, their commits
  from the revision that this flake stores in each of them, and the commits' subjects
  from the checkout through read-only `git` calls that take no locks. A running rebuild
  is recognized by its process, and its usual duration comes from the times that
  `nixos-rebuild-desktop` and `nh` already record.
- Machine state: `/proc` and `/sys` are read every two seconds, only while the ring is
  open. The daemon never writes to the store, the profiles or the checkout.
- Package search: `pkgs/package-index` lists the packages of the pinned nixpkgs in one
  text file. It is a normal derivation, built in the sandbox in about 20 seconds, and
  again only after nixpkgs moves. Searching reads that file and starts no Nix process.
- Idle: no discovery timer. `desktop-ring-menu.service` keeps one UI process
  waiting on `menu.sock` with GTK and fonts loaded; it has no window and no timers
  until a key press arrives. Only disconnected
  backends use capped exponential reconnect backoff. Request / operation
  deadlines protect against stalled IPC; there are no startup sleep sequences.
- Key press: `desktop-ring menu` connects to `menu.sock`, which toggles the ring.
  When the waiting process is stopped, it starts `desktop-ring-ui` for that one
  visit instead. The UI is a separate crate so that the daemon and command line do
  not load GTK, and it draws with Cairo because a GPU context costs more to start
  and to keep than these small drawings.
- Sleep: the existing Hypridle service stays active for logind sleep/lock
  coordination. It releases the delay inhibitor only after Wayland lock
  notification (`inhibit_sleep = 3`), as described in the
  [Hypridle documentation](https://wiki.hypr.land/hypr-ecosystem/user/hypridle/).
  Automatic idle locking remains opt-in through the existing toggle; turning it
  off removes the idle listener without stopping sleep protection. No automatic
  suspend, hibernation, lid policy, or extra power daemon is added.
- Private control socket: `$XDG_RUNTIME_DIR/desktop-ring/control.sock`, containing
  directory mode 0700 and socket mode 0600. One daemon serves the ring and any CLI
  clients the same snapshots. Slow device operations stay outside GTK's input loop.

Source: `dotfiles/desktop-ring/.local/share/desktop-ring/` with separate `core/`,
`monitors/`, `audio/`, `bluetooth/`, `power/`, `nix/`, `vitals/` and `profiles/`
modules, and the window in the `ui/` crate. There, `ring.rs` holds navigation,
`scene.rs` layout and motion, and `main.rs` input and requests. To extend it,
add a backend state / event / action and produce `Menu` / `Entry` values in the
menu-model builder. GTK rendering and navigation contain no subsystem-specific
commands. Recursive entries support arbitrary depth.

The NixOS logo is by Tim Cuthbertson, licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) and taken from
[nixos-artwork](https://github.com/NixOS/nixos-artwork). The ring draws it in the
desktop's colors.

## Native audio connection

The worker exchanges commands and snapshots with Tokio through channels. The
[PulseAudio asynchronous API](https://www.freedesktop.org/software/pulseaudio/doxygen/async.html)
multiplexes commands and events on one context, and its
[subscription API](https://www.freedesktop.org/software/pulseaudio/doxygen/subscribe.html)
identifies the changed object. The worker subscribes before the initial
snapshot, and retains the existing coalescing and readback behavior. This uses
the existing Pulse-facing device model because
[PipeWire's Pulse server](https://docs.pipewire.org/page_module_protocol_pulse.html)
supports libpulse clients. WirePlumber retains policy and persistence.

Connection setup and each discovery/action batch have five-second deadlines.
Timed-out operations are cancelled and their context discarded; only disconnected
connections use capped exponential reconnect backoff (1–30 seconds). Native
objects are destroyed under the mainloop lock before its thread stops. SIGINT
and SIGTERM remain selectable during backend waits; shutdown wakes the worker
during connection setup, an operation, or reconnect backoff, and joins it.
The client never autospawns the audio server. No polling timer runs while a
healthy connection is idle. Per-device targeted refresh remains a possible
future optimization; current refreshes deliberately retain full snapshots.

The Rust binding is pinned with a local source patch under
`dotfiles/desktop-ring/.local/share/desktop-ring/vendor/`. The unmodified 2.30.1
release loses ownership of callbacks when an operation is cancelled. The patch
retains that pointer for cancellation and avoids freeing an already completed
callback again. A regression verifies capture destruction exactly once for
cancellation, repeated cancellation/drop, and cancellation after completion.
It fails against the unpatched release. Source provenance and original licenses
are retained with the dependency; Cargo applies the same source patch on both
NixOS and other distributions.

## Diagnostics and validation

`desktop-ring status` prints identities, modes, matched profile, selected
position, devices, current defaults and errors as JSON. `desktop-ring rescan`
reloads settings and reevaluates devices; changing module booleans requires a
service restart so watcher lifetimes match the new configuration. Use
`journalctl --user -u desktop-ring -u desktop-ring-menu` for IPC / backend errors.

Build with `nix build .#desktop-ring`. Tests run during the Nix package build;
`nix develop .#rust-desktop` also supplies cargo / clippy / rustfmt. Flake checks
include `desktop-ring`, `ring-integration`, the real generated Lua bindings in
`hyprland-config`, and existing portable / desktop behavior checks.
Audio integration tests use private daemon and PulseAudio sockets, null speakers
and microphones, and no session/system D-Bus connection. They exercise volume
and mute readback, default selection, hotplug, server restarts, setup/operation
deadlines, worker shutdown and optional playback/recording stream moves. Tests
reselect an existing default with streams on another device to isolate explicit
stream moves from the server's own default-change policy. Filter/virtual streams
are excluded. A `pactl` trap and stable native client index check that the ring
uses one connection and no audio subprocesses; test controls use `pactl` only
against the private fixture. They do not access live audio. Timing tests use
Tokio's paused clock to verify quiet-window and maximum-wait behavior.

Real stationary acceptance includes portrait placement / mode readback, audio
output and microphone selection, volume / mute round trips with original
settings restored, live subscription delivery, layer-shell display placement,
and keyboard selection / automatic dismissal. BlueZ API integration is tested
against a private D-Bus fixture because this stationary currently exposes no
Bluetooth adapter. The full three-monitor stationary hotplug has also been physically verified.
Laptop topology is covered by tests / observed identifiers; laptop hotplug and
suspend acceptance still require those real hardware sessions. The Arch reference is
never activated or modified.
