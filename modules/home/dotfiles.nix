{ config, profile, ... }:
let
  root = ../../dotfiles;
  deployment = import ../../lib/dotfiles.nix { inherit root; };
in
{
  home.file = builtins.listToAttrs (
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
