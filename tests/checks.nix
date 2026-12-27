{
  pkgs,
  packages,
  self,
}:
{
  desktop-search =
    pkgs.runCommand "desktop-search-integration"
      {
        nativeBuildInputs = [
          pkgs.python3
          pkgs.fd
        ];
      }
      ''
        export PYTHONDONTWRITEBYTECODE=1
        export DESKTOP_SEARCH_TEST_BINARY=${packages.desktop-search}/bin/desktop-search
        python ${./test_desktop_search.py} -v
        touch "$out"
      '';
  dotfiles-parity =
    let
      deployment = import ../lib/dotfiles.nix { };
      dots = "${../dotfiles}/";
      # Home Manager links these targets to Nix-built programs instead of the
      # portable launchers Stow links at the same paths.
      nixPrograms =
        home:
        {
          ".local/bin/desktopctl" = "${packages.desktop-tools}/bin/desktopctl";
          ".local/bin/gamer-mode" = "${packages.desktop-tools}/bin/gamer-mode";
          ".local/bin/desktop-bar" = "${packages.desktop-bar}/bin/desktop-bar";
          ".local/bin/ssh" = "${packages.hendrix-vpn.launcher}/bin/hendrix-ssh";
        }
        // pkgs.lib.optionalAttrs home.desktop.fullApplications (
          pkgs.lib.genAttrs' [ "luau-lsp" "lune" "rojo" "selene" "stylua" "wally" ] (
            tool: pkgs.lib.nameValuePair ".local/bin/${tool}" (pkgs.lib.getExe packages.${tool})
          )
        );
      # Generated from the portable file (terminal scaling, the declarative
      # weather key path, Roblox Studio window rules); compared by target only.
      # Neither configuration contains the weather credential.
      nixGenerated =
        home:
        [
          ".config/desktop/weather.json"
          ".config/ghostty/config"
        ]
        ++ pkgs.lib.optional home.desktop.fullApplications ".config/hypr/windows.lua";
      homes = pkgs.lib.genAttrs [ "desktop" "lambda" "desktop-live" ] (
        host:
        let
          home = self.nixosConfigurations.${host}.config.home-manager.users.simon;
          programs = nixPrograms home;
          generated = nixGenerated home;
        in
        # A change in the pinned Home Manager helper interface should leave the
        # stock code intact and be visible when testing the new pin.
        assert pkgs.lib.hasInfix "-home-links.py check " home.home.activation.checkLinkTargets.data;
        assert pkgs.lib.hasInfix "-home-links.py link " home.home.activation.linkGeneration.data;
        map (
          item:
          let
            file = home.home.file.${item.target};
          in
          {
            target = file.target;
            source =
              if programs ? ${item.target} then
                assert toString file.source == programs.${item.target};
                item.source
              else if item.target == ".config/Code/User/settings.json" && host != "desktop-live" then
                assert
                  toString file.source == toString (
                    home.lib.file.mkOutOfStoreSymlink "${home.home.homeDirectory}/nixos-config/dotfiles/${item.source}"
                  );
                item.source
              else if builtins.elem item.target generated then
                item.source
              else
                pkgs.lib.removePrefix dots (toString file.source);
          }
        ) deployment.files
      );
      expected = pkgs.writeText "home-manager-dotfiles.json" (builtins.toJSON homes);
    in
    pkgs.runCommand "dotfiles-parity"
      {
        nativeBuildInputs = [
          pkgs.python3
          pkgs.bash
          pkgs.stow
          pkgs.nix
        ];
      }
      ''
        export HOME="$TMPDIR/home" PYTHONDONTWRITEBYTECODE=1
        mkdir -p "$HOME"
        python ${../.}/tests/test_dotfiles.py
        python ${../.}/tests/test_home_links.py
        python ${../.}/tests/dotfiles-parity.py ${../.} ${expected}
        touch "$out"
      '';
  rebuild-workflow =
    pkgs.runCommand "rebuild-workflow"
      {
        nativeBuildInputs = with pkgs; [
          python3
          git
          bash
          coreutils
          util-linux
          shellcheck
        ];
        REBUILD_SCRIPT = ../scripts/nixos-rebuild-desktop.sh;
        NH_SCRIPT = ../scripts/nh-timed.sh;
      }
      ''
        export PYTHONDONTWRITEBYTECODE=1
        shellcheck "$REBUILD_SCRIPT" "$NH_SCRIPT"
        python ${./test_rebuild.py} -v
        python ${./test_nh_timed.py} -v
        touch "$out"
      '';
  git-push-check =
    pkgs.runCommand "git-push-check"
      {
        nativeBuildInputs = with pkgs; [
          python3
          git
          gitleaks
        ];
      }
      ''
        export PYTHONDONTWRITEBYTECODE=1
        cp -r ${../dotfiles/git/.config/git} git
        chmod -R u+w git
        patchShebangs git
        export GIT_CONFIG_DIR=$PWD/git
        python ${./test_git_push_check.py} -v
        touch "$out"
      '';
  file-picker-integration =
    let
      homes = map (host: self.nixosConfigurations.${host}.config.home-manager.users.simon) [
        "desktop"
        "lambda"
      ];
    in
    assert builtins.all (
      home:
      !(builtins.hasAttr "desktop-pdf-picker" home.systemd.user.services)
      &&
        home.systemd.user.services.desktop-file-picker.Service.ExecStart == [
          "${packages.file-picker}/bin/file-picker --prepare-terminal"
        ]
    ) homes;
    pkgs.runCommand "file-picker-integration" { nativeBuildInputs = [ pkgs.python3 ]; } ''
      export HOME="$TMPDIR/home" PYTHONDONTWRITEBYTECODE=1
      mkdir -p "$HOME"
      python ${./file-picker-smoke.py} ${packages.file-picker}/bin/file-picker-native ${../scripts/render-user-units.py}
      touch "$out"
    '';
  storage-integration =
    let
      desktop = self.nixosConfigurations.desktop.config;
      live = self.nixosConfigurations.desktop-live.config;
      existing = desktop.workstation.storage.existingBtrfs;
      # Evaluation-only fixtures: these never run Disko or activate a system.
      fresh =
        (self.nixosConfigurations.desktop.extendModules {
          modules = [
            {
              workstation.storage.existingBtrfs = pkgs.lib.mkForce null;
              workstation.backupsVerified = pkgs.lib.mkForce true;
            }
          ];
        }).config;
      unreviewed =
        (self.nixosConfigurations.desktop.extendModules {
          modules = [
            {
              workstation.storage.existingBtrfs = pkgs.lib.mkForce null;
              workstation.backupsVerified = pkgs.lib.mkForce false;
            }
          ];
        }).config;
    in
    assert live.disko.devices.disk == { };
    assert unreviewed.disko.devices.disk == { };
    assert fresh.disko.devices.disk.system.device == desktop.workstation.targetDisk;
    assert existing == null || desktop.disko.devices.disk == { };
    assert
      existing == null
      || desktop.fileSystems."/".device == "/dev/disk/by-uuid/${existing.filesystemUuid}";
    assert
      existing == null
      || builtins.elem "subvol=${existing.subvolumePrefix}-root" desktop.fileSystems."/".options;
    assert
      existing == null
      || builtins.elem "subvol=${existing.subvolumePrefix}-home" desktop.fileSystems."/home".options;
    assert
      existing == null
      || desktop.boot.initrd.luks.devices.cryptroot.device == "/dev/disk/by-uuid/${existing.luksUuid}";
    pkgs.runCommand "storage-integration" { } ''
      touch "$out"
    '';
  obs-integration =
    let
      home = self.nixosConfigurations.desktop.config.home-manager.users.simon;
    in
    assert builtins.hasAttr "obsDefaults" home.home.activation;
    assert !(builtins.hasAttr ".config/obs-studio/basic/scenes/Untitled.json" home.home.file);
    pkgs.runCommand "obs-integration"
      {
        src = pkgs.lib.fileset.toSource {
          root = ../.;
          fileset = pkgs.lib.fileset.unions [
            ./test_obs.py
            ../dotfiles/obs
          ];
        };
        nativeBuildInputs = [
          pkgs.python3
          pkgs.fontconfig
          pkgs.bash
        ];
        FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ packages.obs-font ]; };
      }
      ''
        export HOME="$TMPDIR/home" PYTHONDONTWRITEBYTECODE=1
        mkdir -p "$HOME"
        python "$src/tests/test_obs.py"
        test "$(fc-match --format '%{family[0]}' 'URW Bookman:style=Demi')" = 'URW Bookman'
        ${packages.obs-studio}/bin/obs --version
        touch "$out"
      '';
  desktop-ring = packages.desktop-ring;
  ring-integration =
    let
      live = self.nixosConfigurations.desktop-live.config.home-manager.users.simon;
      laptop = self.nixosConfigurations.lambda.config.home-manager.users.simon;
    in
    assert live.desktop.ring.enable;
    assert !live.desktop.ring.settings.laptop;
    assert laptop.desktop.ring.settings.laptop;
    assert live.desktop.ring.settings.power;
    assert builtins.elem "desktop-session.target"
      live.systemd.user.services.desktop-hypridle.Install.WantedBy;
    assert live.home.pointerCursor.enable;
    assert live.home.pointerCursor.name == "Adwaita";
    assert live.home.pointerCursor.size == 24;
    assert !(builtins.hasAttr "desktop-monitor-watch" live.systemd.user.services);
    assert builtins.elem "desktop-session.target"
      live.systemd.user.services.desktop-ring-menu.Install.WantedBy;
    assert !(pkgs.lib.hasInfix "/nix/store" laptop.xdg.configFile."desktop/ring-bindings.lua".text);
    pkgs.runCommand "ring-integration" { nativeBuildInputs = [ pkgs.python3 ]; } ''
      # The ring does not start with a configuration that it does not understand.
      for config in ${live.xdg.configFile."desktop/ring.json".source} ${
        laptop.xdg.configFile."desktop/ring.json".source
      }; do
        DESKTOP_RING_CONFIG=$config ${packages.desktop-ring}/bin/desktop-ring config > effective.json
      done
      python - <<'PYTEST'
      import json
      from pathlib import Path
      laptop = json.load(open("effective.json"))["nix"]
      assert laptop["flake"] == "${laptop.desktop.rebuild.repository}"
      assert [way["label"] for way in laptop["rebuild"]] == ["Switch", "Test", "Boot", "Build only", "Update"]
      lines = [line.split("\t") for line in Path(laptop["packages"]).read_text().splitlines()]
      assert len(lines) > 20000 and all(len(line) == 4 for line in lines)
      packages = {name: facts for name, *facts in lines}
      for name in ["hello", "git", "ripgrep", "firefox", "linuxPackages", "cbonsai"]:
          assert (name in packages) == (name != "linuxPackages"), name
      assert all(packages["hello"])
      # One is read from its file, the other has to be evaluated.
      assert packages["ripgrep"][1] == "rg" and packages["neovim"][1] == "nvim"
      config = json.load(open("${live.xdg.configFile."desktop/ring.json".source}"))
      assert config["monitors"] and config["audio"] and config["bluetooth"] and config["power"]
      assert config["laptop"] is False
      assert "${live.desktop.ring.menuKey}" == "SUPER + R"
      PYTEST
      touch "$out"
    '';
  kunet =
    let
      host = self.nixosConfigurations.lambda.config;
      hooks = host.environment.etc;
      launcher = host.home-manager.users.simon.home.file.".local/bin/kunet".source;
    in
    pkgs.runCommand "kunet" { } ''
      # Source the hooks just as vpnc does, with no access to the routing table.
      ip() { echo "$*"; }
      for hook in ${hooks."vpnc/post-connect.d/kunet".source} ${hooks."vpnc/reconnect.d/kunet".source}; do
        TUNDEV=kuvpn
        test -z "$(source "$hook")"
        HENDRIX_SPLIT_TUNNEL_V1=1
        TUNDEV=tun0
        test -z "$(source "$hook")"
        TUNDEV=kuvpn
        source "$hook" > actual
        diff -u - actual <<'ROUTES'
      -4 route replace 192.38.114.4/32 dev kuvpn
      -4 route replace 130.226.237.87/32 dev kuvpn
      -4 route replace 130.226.237.79/32 dev kuvpn
      -4 route replace 130.226.237.49/32 dev kuvpn
      -4 route replace 192.38.114.10/32 dev kuvpn
      ROUTES
        unset HENDRIX_SPLIT_TUNNEL_V1
      done

      export XDG_DATA_HOME="$PWD" PATH="$PWD:$PATH"
      mkdir hendrix
      cat > hendrix/hendrix.py <<'PY'
      def ensure_vpn():
          print("vpn", flush=True)
      PY
      cat > xdg-open <<'SH'
      #!${pkgs.runtimeShell}
      echo "$@"
      SH
      chmod +x xdg-open
      ${launcher} > actual
      printf 'vpn\nhttps://kunet.ku.dk/\n' | diff -u - actual
      echo 'def ensure_vpn(): raise RuntimeError("offline")' > hendrix/hendrix.py
      if ${launcher} > actual 2> error; then exit 1; fi
      test ! -s actual
      grep -qx offline error
      touch "$out"
    '';
  private-runtime-integration =
    let
      live = self.nixosConfigurations.desktop-live.config;
      home = live.home-manager.users.simon;
      canvasHomes = map (host: self.nixosConfigurations.${host}.config.home-manager.users.simon) [
        "desktop"
        "lambda"
      ];
    in
    assert builtins.hasAttr "ku-vpn" live.systemd.services;
    assert (live.systemd.services.ku-vpn.wantedBy or [ ]) == [ ];
    assert !(builtins.hasAttr ".config/dictate/secrets.env" home.home.file);
    assert !(builtins.hasAttr ".config/hendrix/totp.json" home.home.file);
    assert home.programs.gh.enable;
    assert home.desktop.rebuild.action == "test";
    assert home.desktop.rebuild.target == "desktop-live";
    assert
      self.nixosConfigurations.lambda.config.home-manager.users.simon.desktop.rebuild.action == "switch";
    assert
      self.nixosConfigurations.lambda.config.home-manager.users.simon.desktop.rebuild.target == "lambda";
    assert !(builtins.hasAttr ".config/gh/hosts.yml" home.home.file);
    assert !(builtins.hasAttr ".netrc" home.home.file);
    # The Canvas token stays in private files, never in the world-readable store.
    assert builtins.all (
      canvasHome:
      !(builtins.any (file: pkgs.lib.hasPrefix ".config/canvas-mcp/" file.target) (
        builtins.attrValues canvasHome.home.file
      ))
      && !(pkgs.lib.hasPrefix builtins.storeDir (
        toString (canvasHome.systemd.user.services.canvas-mcp.Service.EnvironmentFile or "")
      ))
    ) canvasHomes;
    pkgs.runCommand "private-runtime-integration" { nativeBuildInputs = [ pkgs.openssh ]; } ''
      grep -q HENDRIX_SPLIT_TUNNEL_V1 ${packages.hendrix-vpn}/bin/ku-vpn
      ssh -G -F ${home.home.file.".ssh/config".source} hendrix > config
      grep -qx 'hostname hendrixgate.unicph.domain' config
      grep -qx 'user zlp616' config
      grep -qx 'stricthostkeychecking true' config
      touch "$out"
    '';
  live-session-launcher =
    let
      launcher =
        self.nixosConfigurations.desktop-live.config.programs.uwsm.waylandCompositors.desktop.binPath;
    in
    pkgs.runCommand "live-session-launcher" { } ''
      # UWSM must be able to read its launcher as an unprivileged user.
      test -r ${launcher}
      test -x ${launcher}
      touch "$out"
    '';
  live-fonts =
    let
      live = self.nixosConfigurations.desktop-live.config;
    in
    assert live.fonts.fontconfig.enable;
    pkgs.runCommand "live-fonts"
      {
        nativeBuildInputs = [ pkgs.fontconfig ];
      }
      ''
        # Exercise the actual live system configuration without activating it.
        root="$TMPDIR/font-root"
        mkdir -p "$root/etc" "$root/nix" "$TMPDIR/config" "$TMPDIR/cache"
        ln -s /nix/store "$root/nix/store"
        ln -s ${live.environment.etc.fonts.source} "$root/etc/fonts"
        export FONTCONFIG_SYSROOT="$root"
        export FONTCONFIG_FILE=/etc/fonts/fonts.conf FONTCONFIG_PATH=/etc/fonts
        export XDG_CONFIG_HOME="$TMPDIR/config" XDG_CACHE_HOME="$TMPDIR/cache"
        for family in 'JetBrainsMono Nerd Font' 'Symbols Nerd Font'; do
          actual=$(fc-match --format '%{family[0]}' "$family")
          test "$actual" = "$family" || {
            echo "Expected $family, matched $actual" >&2
            exit 1
          }
        done
        test "$(fc-match --format '%{style[0]}' 'JetBrainsMono Nerd Font:weight=demibold')" = SemiBold
        touch "$out"
      '';
  hyprland-config =
    let
      home = self.nixosConfigurations.desktop-live.config.home-manager.users.simon;
      # The parser reads these exact commands without executing them. Generating
      # their Lua text does not require building the menu or rebuild executables.
      generatedLua =
        name:
        pkgs.writeText name (
          builtins.unsafeDiscardStringContext home.xdg.configFile."desktop/${name}".text
        );
      laptop = self.nixosConfigurations.lambda.config.home-manager.users.simon;
      laptopLua =
        name:
        pkgs.writeText "lambda-${name}" (
          builtins.unsafeDiscardStringContext laptop.xdg.configFile."desktop/${name}".text
        );
      laptopWindows = laptop.home.file.".config/hypr/windows.lua".source;
    in
    pkgs.runCommand "hyprland-config"
      {
        nativeBuildInputs = [
          pkgs.bash
          pkgs.stow
          pkgs.gnugrep
          pkgs.python3
          (pkgs.lib.getBin packages.hyprspace.compositor)
        ];
      }
      ''
        mkdir -p "$TMPDIR/home"
        bash ${../.}/scripts/stow-portable "$TMPDIR/home" --apply > "$TMPDIR/stow.log" 2>&1
        export HOME="$TMPDIR/home"
        export XDG_CONFIG_HOME="$HOME/.config" XDG_STATE_HOME="$HOME/.local/state"
        export XDG_DATA_HOME="$HOME/.local/share" XDG_RUNTIME_DIR="$TMPDIR/runtime"
        export HYPRSPACE_PLUGIN=${packages.hyprspace}/lib/libhyprspace.so
        unset HYPRLAND_INSTANCE_SIGNATURE WAYLAND_DISPLAY DISPLAY
        mkdir -p "$XDG_RUNTIME_DIR"
        mkdir -p "$HOME/.config/desktop"
        cp ${generatedLua "ring-bindings.lua"} "$HOME/.config/desktop/ring-bindings.lua"
        cp ${generatedLua "cursor.lua"} "$HOME/.config/desktop/cursor.lua"
        cp ${generatedLua "rebuild-bindings.lua"} "$HOME/.config/desktop/rebuild-bindings.lua"
        cp ${../hosts/desktop/monitors.lua} "$HOME/.config/desktop/monitors.lua"
        for theme in "$HOME/.config/desktop/themes/"*; do
          python "$HOME/.local/share/desktop-tools/desktopctl.py" theme set "$(basename "$theme")" --no-reload
          if ! Hyprland --verify-config --config "$HOME/.config/hypr/hyprland.lua" > "$TMPDIR/hyprland.log" 2>&1; then
            echo "Theme configuration failed: $theme"
            cat "$TMPDIR/hyprland.log"
            exit 1
          fi
          grep -F 'config ok' "$TMPDIR/hyprland.log"
        done
        # NixOS hosts declare the plugin in paths.json, which hyprspace.lua reads
        # directly; the theme runs above used the portable desktopctl fallback.
        printf '{"hyprspace":"%s"}\n' "$HYPRSPACE_PLUGIN" > "$HOME/.config/desktop/paths.json"
        if ! Hyprland --verify-config --config "$HOME/.config/hypr/hyprland.lua" > "$TMPDIR/hyprland.log" 2>&1; then
          echo "Configuration with a declared Hyprspace path failed"
          cat "$TMPDIR/hyprland.log"
          exit 1
        fi
        grep -F 'config ok' "$TMPDIR/hyprland.log"
        # lambda adds the laptop cycle binding and, with the full application set,
        # the Roblox Studio window rules; parse its generated files once. The
        # earlier copies are read-only store files, so install replaces them.
        install -m 644 ${laptopLua "ring-bindings.lua"} "$HOME/.config/desktop/ring-bindings.lua"
        install -m 644 ${laptopLua "cursor.lua"} "$HOME/.config/desktop/cursor.lua"
        install -m 644 ${laptopLua "rebuild-bindings.lua"} "$HOME/.config/desktop/rebuild-bindings.lua"
        install -m 644 ${../hosts/lambda/monitors.lua} "$HOME/.config/desktop/monitors.lua"
        rm "$HOME/.config/hypr/windows.lua"
        install -m 644 ${laptopWindows} "$HOME/.config/hypr/windows.lua"
        if ! Hyprland --verify-config --config "$HOME/.config/hypr/hyprland.lua" > "$TMPDIR/hyprland.log" 2>&1; then
          echo "lambda configuration failed"
          cat "$TMPDIR/hyprland.log"
          exit 1
        fi
        grep -F 'config ok' "$TMPDIR/hyprland.log"
        touch "$out"
      '';
  desktop-behavior =
    pkgs.runCommand "desktop-behavior"
      {
        # Supply the packaged helpers so the fixtures never build inside the sandbox.
        SLICER3D_CLEANUP = "${packages.slicer3d.cleanup}/bin/slicer3d-cleanup";
        SLICER3D_LAUNCHER = packages.slicer3d.launcher;
        DESKTOP_SEARCH_TEST_BINARY = "${packages.desktop-search}/bin/desktop-search";
        nativeBuildInputs = [
          (pkgs.python3.withPackages (python: [ python.pyte ]))
          packages.project-picker-tui
          packages.desktop-transcode
          (pkgs.lib.getBin packages.hyprspace.compositor)
          pkgs.fd
          pkgs.nodejs
          pkgs.matugen
          pkgs.bash
          pkgs.git
          pkgs.imagemagick
          pkgs.file
          pkgs.stow
          pkgs.util-linux
          pkgs.procps
          pkgs.nix
        ];
      }
      ''
        cp -r ${../.} source
        chmod -R u+w source
        # The build sandbox only provides /bin/sh; every real host has /usr/bin/env.
        patchShebangs --build source/dotfiles > /dev/null
        cd source
        export HOME="$TMPDIR/home" PYTHONDONTWRITEBYTECODE=1
        export XDG_RUNTIME_DIR="$TMPDIR/runtime"
        export HENDRIX_SSH_BINARY=${packages.hendrix-vpn.launcher}/bin/hendrix-ssh
        mkdir -m 700 "$HOME" "$XDG_RUNTIME_DIR"
        python -m unittest discover -s tests -v
        node --test tests/project-picker.test.mjs dotfiles/chrome/.local/share/browser-extensions/pdf-copy/tests/convert.test.mjs
        mkdir -p "$TMPDIR/tools" "$TMPDIR/media"
        export TRANSCODE_TEST_CLIPBOARD="$TMPDIR/clipboard"
        cat > "$TMPDIR/tools/wl-copy" <<'SH'
        #!${pkgs.bash}/bin/bash
        cat > "$TRANSCODE_TEST_CLIPBOARD"
        SH
        cat > "$TMPDIR/tools/notify-send" <<'SH'
        #!${pkgs.bash}/bin/bash
        exit 0
        SH
        chmod +x "$TMPDIR/tools/"*
        export PATH="$TMPDIR/tools:$PATH"
        magick -size 12x12 xc:blue "$TMPDIR/media/input file.png"
        before=$(sha256sum "$TMPDIR/media/input file.png")
        bash dotfiles/desktop-tools/.local/share/desktop-tools/transcode.sh "$TMPDIR/media/input file.png" jpg low
        test -s "$TMPDIR/media/input file-low.jpg"
        test "$before" = "$(sha256sum "$TMPDIR/media/input file.png")"
        printf '%s\r\n' "file://$TMPDIR/media/input%20file-low.jpg" | cmp - "$TRANSCODE_TEST_CLIPBOARD"
        if bash dotfiles/desktop-tools/.local/share/desktop-tools/transcode.sh "$TMPDIR/media/input file.png" jpg low; then
          echo 'Transcode must not replace an existing output' >&2
          exit 1
        fi
        touch "$out"
      '';
  neovim-startup =
    let
      editors = import ../modules/home/editors.nix {
        config.desktop.fullApplications = false;
        lib = pkgs.lib;
        inherit pkgs packages;
      };
      nixEnvironment =
        pkgs.writeText "neovim-nix-env.lua"
          editors.home.file.".config/nvim/nix-env.lua".text;
    in
    pkgs.runCommand "neovim-startup"
      {
        nativeBuildInputs = [
          pkgs.neovim
          pkgs.git
          pkgs.coreutils
          pkgs.bash
          pkgs.ripgrep
          pkgs.fd
        ];
      }
      ''
        export HOME="$TMPDIR/home" NVIM_NIX_PLUGIN_ROOT=${packages.neovim-plugins}
        export NVIM_MIGRATION_PARSER_MANIFEST=${../pkgs/neovim/parsers.json}
        export NVIM_THEME_SOURCE=${../dotfiles/nvim/.config/nvim/lua/plugins/theme.lua}
        export XDG_STATE_HOME="$HOME/.local/state"
        export XDG_CACHE_HOME="$(mktemp -d /tmp/nvim-migration.XXXXXX)"
        trap 'rm -rf -- "$XDG_CACHE_HOME"' EXIT
        mkdir -p "$HOME/.config/nvim"
        cp -r ${../dotfiles/nvim/.config/nvim}/. "$HOME/.config/nvim/"
        chmod u+w "$HOME/.config/nvim"
        cp ${nixEnvironment} "$HOME/.config/nvim/nix-env.lua"
        mkdir -p "$HOME/.local/share/nvim/site"
        cp -rL ${packages.neovim-plugins}/runtime/. "$HOME/.local/share/nvim/site/"
        chmod u+w "$HOME/.local/share/nvim/site"
        ulimit -c 0
        ulimit -v 3145728
        # A previously opened terminal can retain the old generation's paths.
        NVIM_NIX_PLUGIN_ROOT="$HOME/stale-neovim-plugins" \
          timeout --signal=TERM --kill-after=5s 40s nvim --headless -i NONE \
          --cmd "luafile ${./neovim-pre.lua}" \
          -c "luafile ${./neovim-startup.lua}"
        timeout --signal=TERM --kill-after=5s 10s nvim --headless -u NONE -i NONE \
          -c "luafile ${./neovim-theme.lua}"
        touch "$out"
      '';
  tmux-startup =
    pkgs.runCommand "tmux-startup"
      {
        nativeBuildInputs = with pkgs; [
          tmux
          bash
          coreutils
          gnugrep
          gnused
          gawk
          procps
          gnutar
          gzip
        ];
      }
      ''
        export HOME="$TMPDIR/home" SHELL=${pkgs.bash}/bin/bash
        export TMUX_NIX_PLUGIN_CONF=${packages.tmux-plugins}/init.conf
        export TMUX_MIGRATION_CONFIG=${../dotfiles/tmux/.tmux.conf}
        mkdir -p "$HOME"
        timeout --signal=TERM --kill-after=5s 40s bash ${./tmux-startup.sh}
        touch "$out"
      '';
  zsh-startup =
    pkgs.runCommand "zsh-startup"
      {
        src = pkgs.lib.fileset.toSource {
          root = ../dotfiles;
          fileset = pkgs.lib.fileset.unions [
            ../dotfiles/zsh
            ../dotfiles/oh-my-posh
          ];
        };
        nativeBuildInputs = with pkgs; [
          python3
          zsh
          zoxide
          oh-my-posh
        ];
        ZSH_AUTOSUGGESTIONS_FILE = "${pkgs.zsh-autosuggestions}/share/zsh-autosuggestions/zsh-autosuggestions.zsh";
        ZSH_SYNTAX_HIGHLIGHTING_FILE = "${pkgs.zsh-syntax-highlighting}/share/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh";
      }
      ''
        export PYTHONDONTWRITEBYTECODE=1
        python -m unittest discover -s "$src/zsh/tests" -p 'test_*.py'
        touch "$out"
      '';
  portable-syntax =
    pkgs.runCommand "portable-syntax"
      {
        nativeBuildInputs = [
          pkgs.python3
          pkgs.bash
          pkgs.zsh
          pkgs.lua
          pkgs.stow
          pkgs.shellcheck
        ];
      }
      ''
        python ${./validate.py} ${../.}
        mkdir -p "$TMPDIR/stow-home"
        bash ${../.}/scripts/stow-portable "$TMPDIR/stow-home" > "$TMPDIR/stow.log" 2>&1
        touch "$out"
      '';
}
