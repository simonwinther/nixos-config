# Name, version, main program and description from pkgs/by-name/xx/NAME/package.nix.
# Values that Nix would have to compute stay empty.
function flush() {
  if (name != "") print name "\t" version "\t" program "\t" description
}
function value(line) {
  sub(/^ *[A-Za-z]+ = "/, "", line)
  sub(/";.*/, "", line)
  return line
}
FNR == 1 {
  flush()
  name = FILENAME
  sub(/\/package\.nix$/, "", name)
  sub(/.*\//, "", name)
  version = program = description = ""
}
version == "" && /^ *version = "[^"$]+";/ { version = value($0) }
program == "" && /^ *mainProgram = "[^"$]+";/ { program = value($0) }
description == "" && /^ *description = "[^"$]+";/ { description = value($0) }
END { flush() }
