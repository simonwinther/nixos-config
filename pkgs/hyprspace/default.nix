{ inputs }:
inputs.hyprspace.packages.x86_64-linux.hyprspace.overrideAttrs (old: {
  patches = (old.patches or [ ]) ++ [
    ./desktop-bar.patch
    ./center-launch.patch
    ./free-numbers.patch
    ./window-titles.patch
  ];
})
