# Every package of the pinned nixpkgs with its version, command and description, for searching.
{
  runCommand,
  nix,
  fd,
  gawk,
  stdenv,
  nixpkgs,
}:
runCommand "nixpkgs-packages.tsv"
  {
    nativeBuildInputs = [
      nix
      fd
      gawk
    ];
    inherit nixpkgs;
    inherit (stdenv.hostPlatform) system;
    meta.description = "Names, versions, commands and descriptions of the packages in nixpkgs";
  }
  ''
    export HOME=$TMPDIR NIX_STATE_DIR=$TMPDIR/state
    # Most packages can be read from their files, which takes a tenth of evaluating them.
    fd --type f '^package\.nix$' "$nixpkgs/pkgs/by-name" --max-depth 3 \
      -X awk -f ${./named.awk} > named.tsv
    # Nothing gets built, so the evaluation of the others needs no store.
    nix-instantiate --eval --raw --store dummy:// --option substituters "" \
      ${./rest.nix} --argstr nixpkgs "$nixpkgs" --argstr system "$system" > rest.tsv
    LC_ALL=C sort --unique --field-separator=$'\t' --key=1,1 named.tsv rest.tsv > "$out"
  ''
