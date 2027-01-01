# The top-level packages that have no directory of their own in pkgs/by-name.
{ nixpkgs, system }:
let
  pkgs = import nixpkgs {
    inherit system;
    config = {
      allowAliases = false;
      allowBroken = true;
      allowUnfree = true;
    };
  };
  inherit (pkgs) lib;

  directory = nixpkgs + "/pkgs/by-name";
  shards = lib.filterAttrs (_: type: type == "directory") (builtins.readDir directory);
  named = lib.concatMapAttrs (shard: _: builtins.readDir (directory + "/${shard}")) shards;
  names = lib.filter (name: !named ? ${name}) (lib.attrNames pkgs);

  # Some attributes throw, and others are not packages at all.
  attempt =
    fallback: value:
    let
      result = builtins.tryEval value;
    in
    if result.success then result.value else fallback;
  text =
    value:
    attempt "" (
      lib.optionalString (lib.isString value) (
        lib.replaceStrings [ "\n" "\t" ] [ " " " " ] (builtins.unsafeDiscardStringContext value)
      )
    );
  line =
    name:
    attempt "" (
      let
        package = pkgs.${name};
        version = text (package.version or "");
        program = text (package.meta.mainProgram or "");
        description = text (package.meta.description or "");
      in
      lib.optionalString (lib.isDerivation package) "${name}\t${version}\t${program}\t${description}\n"
    );
in
lib.concatMapStrings line names
