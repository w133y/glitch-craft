//! Controlling the app from AI (MCP): tools, engine, live bridge and headless mode.
pub mod bridge;
pub mod engine;
pub mod headless;
pub mod live;
pub mod tools;

pub use engine::{Host, Reply, call};
pub use headless::HeadlessHost;
