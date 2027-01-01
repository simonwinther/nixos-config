{
  config,
  lib,
  pkgs,
  unstable,
  inputs,
  packages,
  profile,
  ...
}:
let
  inventory = builtins.fromJSON (builtins.readFile ../../docs/inventory/package-map.json);
  agentPackages = import inputs.chatgpt-nixpkgs {
    system = pkgs.stdenv.hostPlatform.system;
    config.allowUnfree = true;
  };
  claudeCode = unstable.claude-code.override {
    manifest = {
      version = "2.1.354";
      platforms.linux-x64 = {
        binary = "claude.zst";
        checksum = "0c55b4b22dc71e21a9083c3850a413c9659d820ef7fd56dd3faaacd463317b3b";
      };
    };
  };
  # Keep the app and its bundled Codex runtime together while Nixpkgs catches up.
  chatgpt = (agentPackages.chatgpt.override { codex = null; }).overrideAttrs (old: {
    passthru = old.passthru // {
      source = rec {
        version = "26.1218.51550";
        src = {
          url = "https://persistent.oaistatic.com/codex-app-prod/linux/deb/pool/main/c/chatgpt/chatgpt_${version}_amd64.deb";
          hash = "sha256-yyNjmfhOfHH1UHvzxfG+vtXh0j5pyUH/0zaJmgBEQgE=";
        };
      };
    };
  });
  # The reference explicitly installed tesseract-data-eng; osd adds orientation
  # detection. The default package bundles all 129 tessdata models (about 1 GB);
  # desktop OCR requests English.
  tesseractEnglish = pkgs.tesseract.override {
    enableLanguages = [
      "eng"
      "osd"
    ];
  };
  vscode = unstable.vscode.overrideAttrs {
    version = "1.148.0";
    src = pkgs.fetchurl {
      name = "VSCode_1.148.0_linux-x64.tar.gz";
      url = "https://update.code.visualstudio.com/1.148.0/linux-x64/stable";
      hash = "sha256-es2vAaHXonxVgoFW7D/b51uOCAkHD+zRDeAixJgqDxY=";
    };
  };
  select =
    row:
    if row.kind == "custom" then
      packages.${row.attribute}
    else
      lib.attrByPath (lib.splitString "." row.attribute)
        (throw "Unmapped application ${row.arch}: ${row.attribute}")
        (if row.source == "unstable" then unstable else pkgs);
  applications =
    map
      (
        row:
        # Compiler wrappers also provide cc/c++; retain GCC as the default.
        if row.arch == "chromium" then
          config.programs.chromium.finalPackage
        else if row.arch == "chatgpt-bin" then
          chatgpt
        else if row.arch == "visual-studio-code-bin" then
          vscode
        else if row.arch == "gcc-fortran" then
          lib.setPrio 30 (select row)
        else if row.arch == "clang" then
          lib.setPrio 20 (select row)
        else if row.arch == "tesseract-data-eng" then
          tesseractEnglish
        else
          select row
      )
      (
        builtins.filter (
          row:
          builtins.elem row.kind [
            "package"
            "custom"
          ]
        ) inventory
      );
  python = unstable.python3.withPackages (
    p: with p; [
      pygobject3
      pillow
      numpy
      scipy
      matplotlib
      pip
      poetry-core
      terminaltexteffects
    ]
  );
in
{
  home.packages = lib.unique (
    (with pkgs; [
      ghostty
      starship
      neovim
      nautilus
      nautilus-python
      hypridle
      hyprlock
      hyprsunset
      hyprpicker
      packages.mako
      swayosd
      awww
      xdg-utils
      xdg-terminal-exec
      wl-clipboard
      brightnessctl
      grim
      slurp
      satty
      tesseractEnglish
      imagemagick
      ffmpeg
      sox
      gpu-screen-recorder
      playerctl
      wireplumber
      pulseaudio
      libnotify
      fzf
      atuin
      fd
      ripgrep
      jq
      eza
      zoxide
      oh-my-posh
      zsh-autosuggestions
      zsh-syntax-highlighting
      stow
      tmux
      impala
      bluetui
      wiremix
      btop
      fastfetch
      git
      git-lfs
      gitleaks
      delta
      lazygit
      yaru-theme
      gnome-themes-extra
      adwaita-icon-theme
      matugen
      wtype
      socat
      python
      zenity
      cmatrix
      glib
      dbus
    ])
    ++ [ unstable.hyprland-preview-share-picker ]
    ++ (with packages; [
      desktop-tools
      desktop-bar
      window-labels
      clipboard-picker
      project-picker-tui
      background-grid
      hyprspace
      desktop-search
      dictate
      file-picker
      dictation-volume-duck
      formula-plot
      cluster-tools
      iphone-transfer
    ])
    ++ lib.optionals config.desktop.fullApplications applications
    ++ lib.optionals config.desktop.fullApplications [
      packages.antigravity-cli
      packages.uipro
      packages.slicer3d
    ]
    ++ lib.optionals config.desktop.fullApplications (
      with pkgs;
      [
        nodejs
        jdk
        # Default JAVA_HOME to the JDK above instead of a second headless JDK.
        (maven.override { jdk_headless = jdk; })
        ant
        gnumake
        gcc
        pkg-config
        unzip
        zip
        cargo-watch
        shellcheck
        shfmt
        dotenv-linter
        black
        isort
        basedpyright
        clang-tools
        lua-language-server
        typescript-language-server
        vscode-langservers-extracted
        nil
        nixfmt
        texlab
        haskell-language-server
        marksman
        yaml-language-server
        cmake-language-server
        bash-language-server
        ruff
        taplo
        tinymist
        sops
        age
        restic
        rclone
      ]
    )
    ++ lib.optionals config.desktop.fullApplications (
      with unstable;
      [
        agentPackages.codex
        cargo
        rustfmt
        clippy
        rust-analyzer
        claudeCode
        github-copilot-cli
        ghui
        pi-coding-agent
        kaggle
        # Preserve Flutter's SDK-root documentation in the merged profile;
        # Playwright's executable uses its own immutable package contents.
        (lib.lowPrio playwright)
      ]
    )
    ++ lib.optionals (profile != "live" && profile != "recovery") (
      with packages;
      [
        breakd
        canvas-mcp
        hendrix-vpn
        ferry
      ]
    )
  );
}
