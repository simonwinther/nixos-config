{
  config,
  lib,
  pkgs,
  host,
  profile,
  packages,
  ...
}:
{
  imports = [
    ./dotfiles.nix
    ./packages.nix
    ./services.nix
    ./desktop-ring.nix
    ./applications.nix
    ./obs.nix
    ./appearance.nix
    ./hendrix.nix
    ./rebuild.nix
    ./credentials.nix
    ./editors.nix
    ./roblox-dev.nix
    (../../hosts + "/${host}/home.nix")
  ];
  options.desktop.outputs = {
    full = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ "*" ];
    };
    minimal = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
    };
  };
  options.desktop.fullApplications = lib.mkOption {
    type = lib.types.bool;
    default =
      !(builtins.elem profile [
        "live"
        "recovery"
      ]);
    description = "Install the complete recorded application collection, including TeX and SDKs.";
  };
  config = {
    home.username = "simon";
    home.homeDirectory = "/home/simon";
    home.stateVersion = "26.05";
    xdg.enable = true;
    home.sessionPath = [ "$HOME/.local/bin" ];
    home.sessionVariables = {
      DESKTOP_DICTATE_BIN = "${packages.dictate}/bin/dictate";
      DOTFILES =
        if profile == "live" then
          "${../../dotfiles}"
        else
          "${config.home.homeDirectory}/nixos-config/dotfiles";
      EDITOR = "nvim";
      VISUAL = "nvim";
      TERMINAL = "ghostty";
      BROWSER = "chromium";
      CHROME_EXECUTABLE = "chromium";
      EZA_CONFIG_DIR = "${config.xdg.stateHome}/desktop/theme";
    };
    systemd.user.sessionVariables = lib.filterAttrs (
      _: value: value != null
    ) config.home.sessionVariables;
    xdg.configFile."desktop/monitors.lua".source = ../../hosts + "/${host}/monitors.lua";
    xdg.configFile."desktop/bar-outputs.json".text = builtins.toJSON (
      config.desktop.outputs // { scale = config.desktop.appearance.barScale; }
    );
    home.file.".config/desktop/weather.json".source = lib.mkForce (
      pkgs.writeText "desktop-weather.json" (
        builtins.toJSON (
          (builtins.fromJSON (builtins.readFile ../../dotfiles/desktop-bar/.config/desktop/weather.json))
          // {
            key_file = "${config.xdg.configHome}/desktop/secrets/weather-key";
          }
        )
      )
    );
    home.activation.desktopStateDirectories = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
      run mkdir -p "$HOME/.local/state/desktop" "$HOME/Pictures" "$HOME/Videos" "$HOME/From iPhone"
    '';
    home.activation.desktopSeedPreferences = lib.hm.dag.entryAfter [ "linkGeneration" ] ''
      run ${packages.desktop-tools}/bin/desktopctl seed-preferences
    '';
    home.activation.agentPreferences = lib.hm.dag.entryAfter [ "desktopSeedPreferences" ] ''
      run ${pkgs.python3}/bin/python3 ${./agent-preferences}/install.py
    '';
  };
}
