{
  config,
  lib,
  pkgs,
  packages,
  host,
  osConfig,
  ...
}:
let
  cfg = config.desktop.ring;
  inherit (config.desktop) rebuild;
  json = pkgs.formats.json { };
  binary = "${packages.desktop-ring}/bin/desktop-ring";
  # Hyprland does not notice when only the generated bindings change, so what they
  # start has to stay in place across rebuilds and garbage collections.
  command = "${config.home.profileDirectory}/bin/desktop-ring";
  service = unit: {
    Unit = {
      PartOf = [ "desktop-session.target" ];
      After = [ "desktop-prepare.service" ];
    }
    // unit.Unit;
    Service = {
      Type = "exec";
      Restart = "on-failure";
      RestartSec = 2;
      UMask = "0077";
      Environment = [ "DESKTOP_RING_CONFIG=${config.xdg.configFile."desktop/ring.json".source}" ];
    }
    // unit.Service;
    Install.WantedBy = [ "desktop-session.target" ];
  };
  # Works on the checkout as it is, and shows what changes before activating anything.
  nh = operation: label: icon: detail: {
    inherit label icon detail;
    command = [
      "nh"
      "os"
      operation
    ]
    ++ lib.optional (operation != "build") "--ask"
    ++ [ rebuild.repository ];
    hold = true;
  };
  entry = lib.types.submodule {
    options =
      let
        flag = description: lib.mkEnableOption description;
        text =
          description:
          lib.mkOption {
            type = lib.types.str;
            default = "";
            inherit description;
          };
      in
      {
        label = lib.mkOption {
          type = lib.types.str;
          description = "Name on the ring.";
        };
        icon = text "A built-in icon such as `music`, a Nerd Font glyph, or an SVG path on a 24-pixel grid.";
        detail = text "What it does, for the center of the ring.";
        command = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "Program and arguments to start.";
        };
        terminal = flag "a terminal window for the command";
        hold = flag "keeping that window open once the command is done";
        confirm = flag "asking for a second press";
        entries = lib.mkOption {
          type = lib.types.listOf entry;
          default = [ ];
          description = "A menu of further entries instead of a command.";
        };
      };
  };
  bind = key: command: description: ''
    hl.unbind(${builtins.toJSON key})
    hl.bind(${builtins.toJSON key}, hl.dsp.exec_cmd(${builtins.toJSON command}), { description = ${builtins.toJSON description} })
  '';
in
{
  options.desktop.ring = {
    enable = lib.mkEnableOption "the hardware-aware desktop control ring" // {
      default = true;
    };
    menuKey = lib.mkOption {
      type = lib.types.str;
      default = "SUPER + R";
      description = "Hyprland key for the universal pie menu.";
    };
    cycleKey = lib.mkOption {
      type = lib.types.str;
      default = "SUPER + CTRL + ALT + M";
      description = "Laptop-only layout cycle key.";
    };
    entries = lib.mkOption {
      type = lib.types.listOf entry;
      default = [ ];
      example = [
        {
          label = "Monitor";
          icon = "eye";
          command = [ "btop" ];
          terminal = true;
        }
      ];
      description = "Own commands and menus for the ring's first level.";
    };
    settings = lib.mkOption {
      type = json.type;
      default = { };
      description = "Declarative subsystem settings and fixed monitor profiles; runtime preferences are stored separately.";
    };
  };
  config = lib.mkIf cfg.enable {
    desktop.ring.settings = {
      monitors = lib.mkDefault true;
      laptop = lib.mkDefault (host == "lambda");
      audio = lib.mkDefault true;
      bluetooth = lib.mkDefault true;
      power = lib.mkDefault true;
      move_streams = lib.mkDefault false;
      internal_scale = lib.mkDefault (if host == "lambda" then 1.2 else 1.0);
      fixed_profiles = lib.mkDefault (
        builtins.fromJSON (builtins.readFile (../../hosts + "/${host}/monitor-profiles.json"))
      );
      laptop_preferences = lib.mkDefault (
        builtins.fromJSON (builtins.readFile (../../hosts + "/${host}/laptop-monitors.json"))
      );
      inherit (cfg) entries;
      nix = {
        flake = lib.mkDefault rebuild.repository;
        packages = lib.mkDefault "${packages.package-index}";
        rebuild = lib.mkDefault (
          lib.optionals osConfig.programs.nh.enable [
            (nh "switch" "Switch" "play" "Build and activate")
            (nh "test" "Test" "eye" "Active until a restart")
            (nh "boot" "Boot" "power" "Active from the next restart")
            (nh "build" "Build only" "hammer" "Without activating it")
          ]
          ++ lib.optional (rebuild.action == "switch") {
            label = "Update";
            icon = "download";
            detail = "Pull, build and activate";
            command = [ "rebuild" ];
            terminal = true;
          }
        );
        edit = lib.mkDefault [
          "desktopctl"
          "launch"
          "editor"
          rebuild.repository
        ];
      };
      theme = {
        background = lib.mkDefault "#000000";
        foreground = lib.mkDefault "#a9b1d6";
        accent = lib.mkDefault "#7aa2f7";
        font = lib.mkDefault "Adwaita Sans";
        icon_font = lib.mkDefault "Symbols Nerd Font";
        radius = lib.mkDefault 214;
        animation_ms = lib.mkDefault 140;
        follow_desktop_palette = lib.mkDefault true;
      };
    };
    home.packages = [ packages.desktop-ring ];
    xdg.configFile."desktop/ring.json".source = json.generate "desktop-ring.json" cfg.settings;
    xdg.configFile."desktop/ring-bindings.lua".text =
      bind cfg.menuKey "${command} menu" "Desktop control ring"
      + lib.optionalString cfg.settings.laptop (
        bind cfg.cycleKey "${command} cycle" "Cycle laptop position"
      );
    systemd.user.services.desktop-ring = service {
      Unit.Description = "Hardware-aware displays and desktop control ring";
      Service = {
        ExecStart = "${binary} daemon";
        ExecReload = "${binary} rescan";
      };
    };
    # The key press falls back to starting the window itself when this is stopped.
    systemd.user.services.desktop-ring-menu = service {
      Unit.Description = "Desktop control ring window, ready for its key press";
      Service.ExecStart = "${binary}-ui --wait";
    };
  };
}
