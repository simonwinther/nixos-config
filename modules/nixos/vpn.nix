{
  config,
  lib,
  pkgs,
  inputs,
  packages,
  unstable,
  profile,
  ...
}:
{
  imports = [
    (
      {
        config,
        lib,
        pkgs,
        ...
      }:
      let
        upstream = import (inputs.unstable + "/nixos/modules/services/networking/nordvpn.nix") {
          inherit config lib pkgs;
        };
      in
      upstream
      // {
        # The 26.05 manual redirect index predates this newer module chapter.
        meta = builtins.removeAttrs (upstream.meta or { }) [ "doc" ];
      }
    )
    (
      let
        # Set this to true before enabling the kill switch or auto-connect: those
        # settings only apply while nordvpnd runs, and nordvpnd now starts only when
        # a client (CLI, GUI or tray) first connects to its socket.
        nordvpnStartsAtBoot = false;
        runtimeDirectory = "/run/nordvpn";
        # nordvpnd writes this on every start so the tray can follow it on demand.
        # It must never be deleted while a session runs: deletion also triggers.
        daemonStartedMarker = "${runtimeDirectory}/daemon-started";
      in
      {
        config = lib.mkIf config.services.nordvpn.enable {
          # nordvpnd.socket (upstream) still listens at boot and activates the daemon.
          systemd.services.nordvpnd.wantedBy = lib.mkIf (!nordvpnStartsAtBoot) (lib.mkForce [ ]);
          # The socket unit creates its parent directory as root:root 0750, which
          # denies the nordvpn group until the daemon has run once and blocks the
          # first connection that should activate it.
          systemd.tmpfiles.settings.nordvpn.${runtimeDirectory}.d = {
            user = config.services.nordvpn.user;
            group = config.services.nordvpn.group;
            mode = "0750";
          };
          systemd.services.nordvpnd.serviceConfig = {
            # Removing the runtime directory on stop or restart would delete the
            # socket inode that nordvpnd.socket keeps listening on.
            RuntimeDirectoryPreserve = "yes";
            # "-": a failed marker write must not fail the VPN daemon.
            ExecStartPost = "-${pkgs.coreutils}/bin/touch ${daemonStartedMarker}";
          };

          # norduserd (tray, notifications) queries nordvpnd as soon as it starts,
          # so starting it at login would activate the daemon. Start it with the
          # daemon instead, and at login only if the daemon is already running.
          systemd.user.paths.norduserd = {
            description = "Start the NordVPN tray when nordvpnd starts";
            wantedBy = [ "default.target" ];
            pathConfig.PathChanged = daemonStartedMarker;
          };
          systemd.user.services.norduserd = {
            serviceConfig.ExecCondition = toString (
              pkgs.writeShellScript "nordvpnd-is-running" ''
                case "$(${pkgs.systemd}/bin/systemctl show --property=ActiveState --value nordvpnd.service)" in
                  active | activating | reloading) exit 0 ;;
                  *) exit 1 ;;
                esac
              ''
            );
          };
        };
      }
    )
  ];
  services.nordvpn = {
    enable =
      !(builtins.elem profile [
        "live"
        "recovery"
      ]);
    package = unstable.nordvpn;
  };
  services.twingate = {
    enable =
      !(builtins.elem profile [
        "live"
        "recovery"
      ]);
    package = unstable.twingate;
  };
  systemd.services.twingate.wantedBy = lib.mkIf config.services.twingate.enable (lib.mkForce [ ]);
  environment.systemPackages = [
    packages.hendrix-vpn
    pkgs.openconnect
  ];
  systemd.services.ku-vpn = {
    # A rebuild must not replay an expired authenticator code or drop an active tunnel.
    restartIfChanged = false;
    description = "KU split-tunnel VPN for Hendrix";
    wants = [ "network-online.target" ];
    after = [ "network-online.target" ];
    serviceConfig = {
      Type = "simple";
      ExecStart = "${packages.hendrix-vpn}/bin/ku-vpn";
      StandardInput = "file:/home/simon/.config/hendrix/password";
      KillSignal = "SIGINT";
      TimeoutStopSec = 15;
      Restart = "no";
    };
  };
  security.sudo.extraRules = [
    {
      users = [ "simon" ];
      commands = [
        {
          command = "${pkgs.systemd}/bin/systemctl start ku-vpn.service";
          options = [ "NOPASSWD" ];
        }
      ];
    }
  ];
}
