# Private runtime credentials

Existing credentials are reused outside the repository and Nix store. Never add
these files to a Stow package, Nix path literal, environment-variable declaration
or source archive.

- `~/.config/dictate/secrets.env`: Soniox live dictation and batch transcription credentials, mode 0600.
- `~/.config/hendrix/ku-password`: existing KU password, mode 0600.
- `~/.config/hendrix/totp.json`: selected existing Netiq token (secret, issuer,
  type, algorithm, digits and period), mode 0600. No browser profile is required.
- `~/.config/hendrix/vpn-auth.json`: mode `totp` and last used time counter.
- `~/.ssh/hendrix_pc` and `.pub`: existing Hendrix SSH identity. Keep the private
  key 0600 and `.ssh` 0700. The alias is declared in `modules/home/hendrix.nix`.

## Syncing application keys between the laptop and stationary PC

The portable `workstation-keys` helper in the dotfiles bin package packs the
application key files into `~/.workstation-keys.age`. Apps keep reading their
usual runtime paths. Refresh the bundle on the laptop after changing a key.
The file list in the helper covers Canvas, weather, dictation, shell keys,
GitHub CLI, netrc, and the my-life, Canvas development and Roblox project
environments. Add a path there when introducing another credential file.
SSH identities, browser sessions, KU passwords and MFA seeds use their own
recovery procedures.

The stationary can restore the global bundle at every Home Manager activation.
Enroll a dedicated age identity under `~/.config/workstation-keys/identity.txt`
on the stationary (owner-only permissions). Include its public recipient with
`workstation-keys pack --recipient PUBLIC_KEY_FILE` on the laptop and transfer the
encrypted bundle to the stationary's `~/.workstation-keys.age`. The laptop's
Hendrix identity remains a recovery recipient. After a rotation, refresh and
transfer the bundle again. A differing destination is reported for review.

For an interactive passphrase transfer to a desktop without a dedicated identity:

```sh
~/nixos-config/dotfiles/bin/.local/bin/workstation-keys pack --passphrase
rsync -av -e ssh ~/.workstation-keys.age stationary:
ssh -t stationary '~/.local/bin/workstation-keys restore --passphrase'
```

Choose a strong passphrase and keep it in your password manager. Restore
checks every destination before writing, skips matching private files and
creates new files with mode 0600. Review any reported conflicts before
repeating restore with `--replace`. Restore project environments into private
working trees and keep their `.env` files ignored by Git.

For key-based operation, plain `pack` uses the existing Hendrix public key.
Use `pack --recipient PUBLIC_KEY_FILE` on each refresh to include a desktop
public key as well, and `restore --identity PRIVATE_KEY_FILE` on that desktop.
Only the encrypted bundle travels between machines.

On NixOS, `~/.local/bin/ssh` is the native launcher (`hendrix-vpn.launcher`),
which passes other hosts straight to OpenSSH and hands only the VPN start to
`hendrix.py`. Other distributions use the portable wrapper, which prefers a
`hendrix-build` launcher from `~/.cache/hendrix/bin`. `ssh hendrix` starts the
on-demand KU VPN if needed, then logs in with the existing identity / saved KU
password. SSH inspection (`-G`, `-O`) does not activate the VPN.

Run `kunet` to open [KUnet](https://kunet.ku.dk/) in the default browser. It
shares the on-demand tunnel with Hendrix without logging in to the cluster.
Starting a separate OpenConnect session with the default script sends ordinary
internet traffic through KU. The shared tunnel keeps the default route and
public DNS in place.

Alongside Hendrix and its DNS servers, the NixOS vpnc hooks route
`kunet.ku.dk`, `id.ku.dk`, `cdn.ku.dk`, `www2.adm.ku.dk` and `sb.stads.ku.dk`
through `kuvpn`.
If sign-in succeeds but the home page stays blank, check that the browser
can load assets from `cdn.ku.dk`. If Selvbetjening shows only the header,
check `www2.adm.ku.dk`. The outer page on `pkunet-webapi.ku.dk` shares
KUnet's address. The enrolment and exam link inside Selvbetjening also
needs the STADS host `sb.stads.ku.dk`. Test it through the menu so the
browser uses the signed-in session.

If KU changes an IPv4 address, update the host routes in
`modules/nixos/vpn.nix` and the expected routes in `tests/checks.nix`.
The hooks run on connection and reconnection. A rebuild leaves an active
tunnel alone, so it can retain the previous routes until the next connection.

The KU service and its narrowly scoped start permission also exist in the live
profile. It has no startup dependency on missing credentials and is not enabled
at boot. The live filesystem remains temporary: restore private state separately
before relying on a reboot. Any recovery copy of credentials on the project SSD
must be encrypted, separate from the public source archive.

The encrypted private recovery bundle is addressed to the existing Hendrix SSH
key. Preserve that original private key independently before erasing Arch; it is
needed to unlock the bundle. The public source archive cannot restore credentials.
The encrypted bundle contains no browser profile or unrelated SSH identities.

Hendrix distributes logins across three gateways. Initial public host keys were
enrolled separately for 10.84.3.160, .168 and .176 through the authenticated KU
VPN, preserving the first accepted .176 key. The shared hostname accepts these
three pinned keys, with strict checking and per-IP checks enabled. They are public
configuration in `hendrix/.config/hendrix/known_hosts`. A later changed key or new
gateway requires review; it is never silently substituted. DIKU documents the
random gateway selection at https://diku-dk.github.io/wiki/slurm-cluster .

Additional approved credentials reuse their existing identities:

- `~/.config/zsh/secrets.zsh`: existing W&B shell key, private mode 0600.
- `~/.netrc`: existing W&B login, private mode 0600.
- `~/.config/gh/hosts.yml`: active GitHub CLI token extracted from the existing
  Arch keyring, mode 0600. The portable Git configuration already delegates
  GitHub and Gist HTTPS authentication to `gh auth git-credential`.
- `~/.config/canvas-mcp/environment`: existing Canvas token and settings, mode
  0600. `canvas-mcp-stdio` loads this private environment for local MCP clients.
  The separately configured, on-demand HTTP service keeps its own environment;
  it does not load the personal stdio token. No background service is added.

Unrelated production SSH identities and browser sessions are not transferred.

The Home Manager `desktop.rebuild` module adds **Super+Ctrl+Alt+N**. It opens
Ghostty and runs `nixos-rebuild-desktop build` against `~/nixos-config`, without
activation. The installed-host `rebuild` command pulls published main, syncs the submodule
pins, builds and switches. The individual operations are also available:

- `nixos-rebuild-desktop sync` initializes or checks out the submodule commits
  recorded in Git, recursively. It permits clean submodules at different commits,
  reports the before/after revisions, and never pulls branches or updates inputs.
- `nixos-rebuild-desktop build` (also the default with no arguments) requires all
  submodules to match their recorded commits. It builds the selected system
  toplevel, refuses lock-file updates and writes a result link and source record.
- `nixos-rebuild-desktop activate` applies that exact recorded output without
  evaluating or building again. It refuses missing/failed builds, changed source
  revisions, or a changed result link. It uses `test` for `desktop-live` and
  `switch` for installed hosts. Run it only on an approved target.

Every action refuses staged, unstaged or untracked file changes in the checkout
and initialized submodules, including nested ones and changes hidden by Git's
submodule-ignore settings. Commit or stash changes before proceeding; there is
no dirty-tree override. A clean submodule revision mismatch must be resolved by
the separate `sync` action or by committing the intended pointer. Builds also
check for source changes before recording their result. A failed build leaves
no output eligible for activation until another build succeeds.

Private logs under `${XDG_STATE_HOME:-~/.local/state}/nixos-rebuild` include the
repository path and commit, lock SHA256, submodule revisions and all phase output,
including preflight failures. `last-log` and `last-exit-code` record the latest
action. Per-target `*-result` links keep successful outputs alive in the Nix
store, and `*-build` files associate them with their source. Concurrent sync,
build and activation actions are blocked. The terminal keeps the result visible
until Enter is pressed. These commands do not generate an ISO, install NixOS or
write installation media. Customize `desktop.rebuild.key` or `.repository`
declaratively if needed.

The NixOS desktop bar reads the existing OpenWeatherMap credential at
`~/.config/desktop/secrets/weather-key` (0600), copied from the reference machine
without changing it. The credential is private runtime state and belongs only in
the encrypted recovery bundle.

## Twingate alongside Tailscale and KU VPN

Twingate installs its DNS proxies and the route-only root domain on `sdwan0`.
Keep those settings so public names can be forwarded and private names can be
resolved by Twingate. KU's more specific `~unicph.domain` still selects `kuvpn`.

On lambda, an uncached public lookup on `sdwan0` timed out while Tailscale's
IPv4 CGNAT drop counter increased. The reply used a Twingate DNS proxy address
inside `100.64.0.0/10`. The workstation's Tailscale iptables patch lets tracked
replies on `sdwan0` return to the NixOS input firewall before that drop. The
same rule covers Twingate's synthetic addresses for private DNS resources.
Unsolicited traffic still encounters Tailscale's original drop rule. The old
DNS guard cleared the proxy addresses during client startup and caused a
separate restart loop. Twingate now owns its link DNS throughout startup.

To check coexistence, query a public name without the resolved cache, confirm
the answer arrived on `sdwan0`, and open an HTTPS site. Connect to the assigned
Twingate resource over SSH, resolve the Hendrix gateway on `kuvpn`, and ping
an online tailnet peer with Tailscale. On an unfamiliar network, arm a local
rollback timer before reproducing a DNS failure.

A Wi-Fi handoff can also leave the proxy using the previous network's DNS
server. This happened while the laptop stayed awake with its lid closed.
The `twingate-uplink.path` unit watches networkd's DHCP leases while Twingate
runs. After a lease change, it checks an uncached public name on the tunnel.
If that lookup fails twice and succeeds on the physical uplink in between,
it restarts Twingate to pick up the current upstream. This briefly interrupts
Twingate connections during recovery. The journal for `twingate-uplink.service`
records each recovery.
