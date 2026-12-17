{
  lib,
  pkgs,
  clang-tools ? pkgs.clang-tools,
}:
let
  sources = builtins.fromJSON (builtins.readFile ./sources.json);
  extensions = lib.mapAttrs (
    _: spec:
    let
      archive = pkgs.fetchurl {
        name = spec.archiveName;
        inherit (spec) url hash;
        # The marketplace serves the VSIX with Content-Encoding: gzip; the
        # locked hashes cover the decoded archive.
        curlOpts = "--compressed";
      };
      nixpkgsExtension =
        if spec.id == "ms-vscode.cpptools" then
          # cpptools links clang-format and clang-tidy from clang-tools; the
          # caller's copy avoids a second LLVM of the same version.
          pkgs.vscode-extensions.ms-vscode.cpptools.override { inherit clang-tools; }
        else
          pkgs.vscode-extensions.${spec.publisher}.${spec.name};
    in
    if
      builtins.elem spec.id [
        "ms-vscode.cpptools"
        "ms-vscode.vscode-speech"
      ]
    then
      # Reuse the pinned Nixpkgs compatibility work: cpptools has its own musl
      # loader and .NET debugger; speech loads its audio library with dlopen.
      nixpkgsExtension.overrideAttrs (old: {
        version = spec.version;
        src = archive;
        passthru = (old.passthru or { }) // {
          migration = spec;
        };
      })
    else
      pkgs.vscode-utils.buildVscodeMarketplaceExtension {
        mktplcRef = {
          inherit (spec) publisher name version;
        };
        vsix = archive;
        dontPatchELF = false;
        nativeBuildInputs = [ pkgs.autoPatchelfHook ];
        buildInputs =
          with pkgs;
          [
            stdenv.cc.cc.lib
            zlib
            openssl
            icu
            libsecret
            libunwind
            glib
            libuuid
            krb5
            cyrus_sasl
            ncurses
            expat
            libxcrypt-legacy
          ]
          ++ lib.optionals (spec.id == "redhat.java") (
            with pkgs;
            [
              libx11
              libxext
              libxrender
              libxtst
              libxi
              alsa-lib
            ]
          )
          ++ lib.optionals (spec.id == "georgewfraser.fsharp-language-server") [
            pkgs.lttng-ust
            pkgs.curl
          ];
        postPatch = lib.optionalString (spec.id == "georgewfraser.fsharp-language-server") ''
          # Apply the same .NET tracing ABI adaptation used by Nixpkgs cpptools.
          find . -name libcoreclrtraceptprovider.so -exec \
            patchelf --replace-needed liblttng-ust.so.0 liblttng-ust.so.1 {} \;
        '';
        postInstall = lib.optionalString (spec.id == "ms-toolsai.jupyter") ''
          # This target uses glibc; retain its Node bindings and omit the unused
          # Alpine/musl variants before checking the native dependencies.
          find "$out" -name '*.musl.node' -delete
        '';
        passthru.migration = spec;
      }
  ) sources;
  forEditor =
    editor:
    builtins.filter (extension: builtins.elem editor extension.migration.editors) (
      builtins.attrValues extensions
    );
  # The source inventory also contains extensions from the migration that we no longer install.
  vscode = map (key: extensions.${key}) [
    "enkia.tokyo-night@1.1.2@undefined"
    "google.colab@0.9.7@universal"
    "james-yu.latex-workshop@10.18.0@undefined"
    "ms-python.black-formatter@2026.6.0@undefined"
    "ms-python.debugpy@2026.6.0@linux-x64"
    "ms-python.python@2026.4.0@linux-x64"
    "ms-python.vscode-pylance@2026.3.1@undefined"
    "ms-python.vscode-python-envs@1.36.0@linux-x64"
    "ms-toolsai.jupyter@2025.9.1@linux-x64"
    "ms-toolsai.jupyter-keymap@1.1.2@undefined"
    "ms-toolsai.jupyter-renderers@1.3.0@undefined"
    "ms-vscode-remote.remote-ssh@0.128.0@undefined"
    "ms-vscode-remote.remote-ssh-edit@0.87.0@undefined"
    "ms-vscode.remote-explorer@0.5.0@undefined"
    "openai.chatgpt@26.825.51511@linux-x64"
    "VSpaceCode.whichkey@0.11.4@universal"
    "vscodevim.vim@1.32.4@universal"
  ];
  cursor = forEditor "cursor";
in
pkgs.runCommand "locked-editor-extensions"
  {
    passthru = { inherit vscode cursor; };
  }
  ''
    mkdir -p "$out/vscode" "$out/cursor"
    ${lib.concatMapStringsSep "\n" (extension: ''
      ln -s ${extension}/share/vscode/extensions/${extension.vscodeExtUniqueId} \
        "$out/vscode/${extension.vscodeExtUniqueId}"
    '') vscode}
    ${lib.concatMapStringsSep "\n" (extension: ''
      ln -s ${extension}/share/vscode/extensions/${extension.vscodeExtUniqueId} \
        "$out/cursor/${extension.vscodeExtUniqueId}"
    '') cursor}
  ''
