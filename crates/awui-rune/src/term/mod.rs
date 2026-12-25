//! Terminal transport and a theme-neutral screen. This module owns no Rune elements:
//! the painter consumes a grid, forwards user input and resizes, and resets on Replay.
pub mod keys;
pub mod link;
pub mod screen;
pub mod transport;
