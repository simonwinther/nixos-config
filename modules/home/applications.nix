{
  config,
  lib,
  pkgs,
  inputs,
  profile,
  ...
}:
let
  inventory = lib.filter (row: row.appId != "com.google.AndroidStudio") (
    builtins.fromJSON (builtins.readFile ../../docs/inventory/flatpak.json)
  );
  interface = builtins.fromJSON (
    builtins.readFile ../../dotfiles/desktop-settings/.config/desktop/interface.json
  );
  applications = builtins.fromJSON (
    builtins.readFile ../../dotfiles/desktop-settings/.config/desktop/applications.json
  );
in
{
  imports = [ inputs.nix-flatpak.homeManagerModules.nix-flatpak ];
  # The picker cannot refresh without its sync extension. Load the declared
  # sources on every browser start instead of relying on manual profile setup.
  # Chromium honors only one --load-extension flag, so join the directories.
  programs.chromium = {
    enable = true;
    commandLineArgs = [
      "--load-extension=${
        lib.concatMapStringsSep "," (name: "${../../dotfiles/chrome/.local/share/browser-extensions + "/${name}"}") [
          "project-picker"
          "chatgpt-scroll-lock"
        ]
      }"
    ];
  };
  # Adwaita is also the reference laptop's default XCursor theme.
  home.pointerCursor = {
    enable = true;
    package = pkgs.adwaita-icon-theme;
    name = interface.cursor-theme;
    size = interface.cursor-size;
    gtk.enable = true;
    x11.enable = true;
  };
  gtk.enable = true;
  # GTK uses these settings on X11/XWayland and its native text-input protocol
  # on Wayland, without a global GTK_IM_MODULE override.
  gtk.gtk2.extraConfig = ''gtk-im-module="fcitx"'';
  gtk.gtk3.extraConfig.gtk-im-module = "fcitx";
  gtk.gtk4.extraConfig.gtk-im-module = "fcitx";
  xdg.configFile."desktop/cursor.lua".text = ''
    hl.env("XCURSOR_THEME", ${builtins.toJSON interface.cursor-theme})
    hl.env("XCURSOR_SIZE", ${builtins.toJSON (toString interface.cursor-size)})
    hl.env("XCURSOR_PATH", ${builtins.toJSON "${config.home.profileDirectory}/share/icons:${config.xdg.dataHome}/icons"})
    -- Adwaita provides XCursor assets; use them instead of Hyprland's fallback.
    hl.config({ cursor = { enable_hyprcursor = false } })
  '';
  dconf.settings =
    lib.mapAttrs' (schema: values: {
      name = lib.replaceStrings [ "." ] [ "/" ] schema;
      value = values;
    }) applications
    // {
      "org/gnome/desktop/interface" = interface;
    };
  services.flatpak = lib.mkIf config.desktop.fullApplications {
    enable = true;
    uninstallUnmanaged = false;
    update.auto.enable = false;
    remotes = [
      {
        name = "flathub";
        location = "https://dl.flathub.org/repo/flathub.flatpakrepo";
      }
      {
        name = "GeForceNOW";
        location = "https://international.download.nvidia.com/GFNLinux/flatpak/geforcenow.flatpakrepo";
      }
    ];
    packages =
      map (row: {
        appId = "${row.appId}/${row.arch}/${row.branch}";
        # Inventory commits record the reference installation, but remotes can
        # prune them. One unavailable downgrade blocks every subsequent app.
        origin = row.origin;
      }) inventory
      ++ [
        {
          appId = "org.audacityteam.Audacity/x86_64/stable";
          origin = "flathub";
        }
      ];
  };
}
