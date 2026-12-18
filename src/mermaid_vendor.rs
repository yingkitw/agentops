//! Mermaid 11 browser bundle (MIT, Knut Sveidqvist) vendored for offline `serve` / `html`.
//! Pinned to 11.6.0 (`src/web/vendor/mermaid-11.6.0.min.js`).

/// Single-file IIFE from `mermaid@11.6.0/dist/mermaid.min.js` (sets `globalThis.mermaid`).
pub const MERMAID_MIN_JS: &str = include_str!("web/vendor/mermaid-11.6.0.min.js");

pub const MERMAID_SERVE_PATH: &str = "/vendor/mermaid.min.js";