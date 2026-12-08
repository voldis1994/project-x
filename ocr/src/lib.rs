//! OCR engine for text and numeric readout from targeted screen regions.
//!
//! Distinguishes exact OCR reads from missing data. Never invents values.
//! Backends: Tesseract (preferred) → local glyph matcher → empty (Missing).
//! On Windows installs, INSTALL.bat may wire Tesseract; this crate also ships
//! a deterministic template digit reader for fixtures and CI.

mod glyph;
mod parse;
mod reader;

pub use parse::{parse_number, parse_signed_number};
pub use reader::OcrEngine;
