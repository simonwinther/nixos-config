{
  lib,
  packages,
  pkgs,
  ...
}:
{
  # Every ssh, including Git's, starts the native launcher directly instead of
  # the portable wrapper's shell and Python. Starting the VPN stays in hendrix.py.
  home.file.".local/bin/ssh".source = lib.mkForce "${packages.hendrix-vpn.launcher}/bin/hendrix-ssh";

  # Reuse the KU login and connection lock without starting an SSH session.
  home.file.".local/bin/kunet".source = pkgs.writeScript "kunet" ''
    #!${pkgs.python3}/bin/python3 -I
    import os
    from pathlib import Path
    import sys

    data = os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share"
    sys.path.insert(0, str(Path(data) / "hendrix"))
    from hendrix import ensure_vpn

    try:
        ensure_vpn()
    except (OSError, RuntimeError) as error:
        sys.exit(str(error))
    os.execlp("xdg-open", "xdg-open", "https://kunet.ku.dk/")
  '';

  # Authentication material remains mutable private state outside the Nix store.
  programs.ssh = {
    enable = true;
    enableDefaultConfig = false;
    includes = [ "~/.ssh/config.d/*.conf" ];
    settings."hendrix hendrixgate" = {
      HostName = "hendrixgate.unicph.domain";
      User = "zlp616";
      IdentityFile = "~/.ssh/hendrix_pc";
      IdentitiesOnly = true;
      StrictHostKeyChecking = "yes";
      CheckHostIP = true;
      UserKnownHostsFile = "~/.config/hendrix/known_hosts";
      ControlMaster = "auto";
      ControlPath = "~/.ssh/control-%C";
      ControlPersist = "10m";
      ServerAliveInterval = 30;
      ServerAliveCountMax = 3;
      ConnectTimeout = 12;
    };
  };
}
