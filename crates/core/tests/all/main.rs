//! Проверки на записях из `testdata/` и на синтетической гитаре.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod accuracy;
mod bass;
mod files;
mod golden;
#[allow(dead_code, reason = "удары нужны только проверке в zd-cli")]
#[path = "../../../cli/src/guitar.rs"]
mod guitar;
mod lessons;
mod muted;
mod session;
mod singing;
mod trial;
