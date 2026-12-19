{
  config,
  lib,
  pkgs,
  profile,
  ...
}:
let
  root = ../../dotfiles;
  deployment = import ../../lib/dotfiles.nix { inherit root; };
  # Interpose only on the two find batches in Home Manager's files.nix.
  # Keep the original helper and its arguments for all non-managed targets.
  batch =
    mode: helper: entry:
    let
      prefix = "-exec bash ";
      suffix = ''-${helper} "$newGenFiles" {} +'';
      runner = ''-exec ${pkgs.python3}/bin/python3 -I -S ${../../scripts/home-links.py} ${mode} ${builtins.storeDir} "''${oldGenPath-}" ${pkgs.bash}/bin/bash '';
    in
    if lib.hasInfix suffix entry.data && builtins.length (lib.splitString prefix entry.data) == 2 then
      entry // { data = builtins.replaceStrings [ prefix ] [ runner ] entry.data; }
    else
      entry;
in
{
  options.home.activation = lib.mkOption {
    apply =
      entries:
      entries
      // {
        checkLinkTargets = batch "check" "check-link-targets.sh" entries.checkLinkTargets;
        linkGeneration = batch "link" "link" entries.linkGeneration;
      };
  };
  config.home.file = builtins.listToAttrs (
    map (item: {
      name = item.target;
      value.source =
        if item.target == ".config/Code/User/settings.json" && profile != "live" then
          # VS Code writes user preferences here. Keep edits in the portable
          # checkout instead of linking this file into the read-only Nix store.
          config.lib.file.mkOutOfStoreSymlink
            "${config.home.homeDirectory}/nixos-config/dotfiles/${item.source}"
        else
          "${root}/${item.source}";
    }) deployment.files
  );
}
