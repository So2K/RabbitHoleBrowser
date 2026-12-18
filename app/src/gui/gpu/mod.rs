//! GPU compositing of the page (Android first). The pure part, testable on
//! any host: what to draw ([`scene`]), which textures are resident
//! ([`tile_cache`]), how a plan is executed against a backend ([`exec`]).

#![allow(dead_code)]

pub mod exec;
pub mod scene;
pub mod sprites;
pub mod tile_cache;

#[cfg(test)]
mod oracle;
