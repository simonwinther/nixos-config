{ config, ... }:
let
  remoteControl = directory: name: {
    Unit.Description = "Claude Remote Control for ${directory}";
    Service = {
      Type = "exec";
      WorkingDirectory = "%h/${directory}";
      ExecStart = "${config.home.profileDirectory}/bin/claude remote-control --name ${name} --spawn same-dir --capacity 1";
      Environment = "PATH=/run/wrappers/bin:${config.home.profileDirectory}/bin:/run/current-system/sw/bin:%h/.local/bin";
      Restart = "always";
      RestartSec = "1min";
    };
    Install.WantedBy = [ "default.target" ];
  };
in
{
  systemd.user.services = {
    claude-remote-control = remoteControl "nixos-config" "lambda";
    claude-remote-control-thesis = remoteControl "dev/thesis" "lambda-thesis";
  };

  desktop.outputs = {
    full = [
      "eDP-1"
      "HDMI-A-1"
    ];
    minimal = [ ];
  };
}
