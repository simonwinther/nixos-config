{ config, ... }:
{
  systemd.user.services.claude-remote-control = {
    Unit.Description = "Claude Remote Control for nixos-config";
    Service = {
      Type = "exec";
      WorkingDirectory = "%h/nixos-config";
      ExecStart = "${config.home.profileDirectory}/bin/claude remote-control --name lambda --spawn same-dir --capacity 1";
      Environment = "PATH=/run/wrappers/bin:${config.home.profileDirectory}/bin:/run/current-system/sw/bin:%h/.local/bin";
      Restart = "always";
      RestartSec = "1min";
    };
    Install.WantedBy = [ "default.target" ];
  };

  desktop.outputs = {
    full = [
      "eDP-1"
      "HDMI-A-1"
    ];
    minimal = [ ];
  };
}
