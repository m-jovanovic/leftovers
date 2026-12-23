//! Compiles the modules that do not need Tauri on their own and runs the tests
//! inside them. On Windows a test program that links Tauri does not start: it
//! lacks the app manifest that Tauri's dialogs need.

#![allow(dead_code)]

#[path = "../src/scanner.rs"]
mod scanner;
#[path = "../src/settings.rs"]
mod settings;
