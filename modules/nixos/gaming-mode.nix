{
  lib,
  pkgs,
  profile,
  ...
}:
let
  helper = pkgs.writeShellApplication {
    name = "gamer-mode-system";
    runtimeInputs = [
      pkgs.python3
      pkgs.systemd
      pkgs.docker-client
      pkgs.cups
    ];
    text = ''
      exec python3 ${../../scripts/gamer-mode-system.py} "$@"
    '';
  };
in
{
  config = lib.mkIf (profile != "recovery" && profile != "live") {
    environment.systemPackages = [ helper ];
    # Only this fixed helper may manage the four optional service groups.
    security.sudo.extraRules = [
      {
        users = [ "simon" ];
        commands =
          map
            (action: {
              command = "${helper}/bin/gamer-mode-system ${action}";
              options = [ "NOPASSWD" ];
            })
            [
              "on"
              "off"
              "status"
            ];
      }
    ];
  };
}
