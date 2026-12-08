//! Керування програмою з ШІ (MCP): інструменти, рушій, живий місток і фоновий режим.
pub mod bridge;
pub mod engine;
pub mod headless;
pub mod live;
pub mod tools;

pub use engine::{Host, Reply, call};
pub use headless::HeadlessHost;
