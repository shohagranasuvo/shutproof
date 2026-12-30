//! Shared by every Shutproof app. Nothing here touches the operating system,
//! apart from [`settings`], which reads and writes one small file.

pub mod engine;
pub mod policy;
pub mod settings;
pub mod snapshot;
pub mod text;
