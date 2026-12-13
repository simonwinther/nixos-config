//! Charts and analyses NixOS build and activation durations recorded by
//! `nixos-rebuild-desktop` and the `nh` wrapper in `times.csv`.

pub mod analysis;
pub mod app;
pub mod cli;
pub mod compare;
pub mod format;
pub mod history;
pub mod logs;
pub mod report;
pub mod stats;
pub mod tui;
pub mod ui;

#[cfg(test)]
mod fixtures;
