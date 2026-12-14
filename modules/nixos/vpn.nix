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
  # networkd can publish new DHCP DNS after Twingate has handled the Wi-Fi
  # carrier event. Its proxy then keeps forwarding to the previous gateway.
  systemd.paths.twingate-uplink = lib.mkIf config.services.twingate.enable {
    wantedBy = [ "twingate.service" ];
    partOf = [ "twingate.service" ];
    pathConfig.PathChanged = "/run/systemd/netif/leases";
  };
  systemd.services.twingate-uplink = lib.mkIf config.services.twingate.enable {
    description = "Recover stale Twingate DNS after a DHCP handoff";
    path = [
      pkgs.coreutils
      pkgs.gawk
      pkgs.iproute2
      pkgs.systemd
    ];
    serviceConfig.Type = "oneshot";
    script = ''
      # Allow networkd to finish applying the lease to resolved.
      sleep 2
      [ -d /sys/class/net/sdwan0 ] || exit 0
      uplink=$(ip -4 route get 1.1.1.1 | awk 'NR == 1 {for (i=1; i<NF; i++) if ($i=="dev") print $(i+1)}')
      [ -n "$uplink" ] && [ -e "/sys/class/net/$uplink/device" ] || exit 0

      resolves() {
        timeout 4 resolvectl query --cache=no --type=A --interface="$1" example.com >/dev/null 2>&1
      }
      resolves sdwan0 && exit 0
      resolves "$uplink" || exit 0
      resolves sdwan0 && exit 0
      echo "DNS works on $uplink but failed twice on sdwan0 after DHCP changed. Refreshing Twingate."
      systemctl try-restart --no-block twingate.service
    '';
  };
  environment.systemPackages = [
    packages.hendrix-vpn
    pkgs.openconnect
  ];
  # KUnet, its sign-in and assets, self-service and STADS need campus access.
  # The kernel drops these host routes with the tunnel.
  environment.etc = lib.genAttrs [ "vpnc/post-connect.d/kunet" "vpnc/reconnect.d/kunet" ] (_: {
    text = ''
      if [ "$TUNDEV" = kuvpn ] && [ "''${HENDRIX_SPLIT_TUNNEL_V1:-}" = 1 ]; then
        ip -4 route replace 192.38.114.4/32 dev kuvpn  # kunet.ku.dk
        ip -4 route replace 130.226.237.87/32 dev kuvpn  # id.ku.dk
        ip -4 route replace 130.226.237.79/32 dev kuvpn  # cdn.ku.dk
        ip -4 route replace 130.226.237.49/32 dev kuvpn  # www2.adm.ku.dk
        ip -4 route replace 192.38.114.10/32 dev kuvpn  # sb.stads.ku.dk
      fi
    '';
  });
  systemd.services.ku-vpn = {
    # A rebuild must not replay an expired authenticator code or drop an active tunnel.
    restartIfChanged = false;
    description = "KU split-tunnel VPN for Hendrix and KUnet";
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
