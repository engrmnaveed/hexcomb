//! Everything Hexcomb knows and does, without any screen.
//!
//! Keys, clicks and answers from background jobs go in. The state of every window comes out, for an interface to draw.
//! Nothing here, or below, may depend on a terminal or graphics library.
mod app;
mod atomic;
pub mod beside;
mod callers;
mod commit;
mod conflicts;
pub mod connect;
pub mod disk;
pub mod fetch;
mod files;
mod inplace;
pub mod jobs;
pub mod keys;
mod layout;
mod leads;
mod log;
pub mod menu;
mod mouse;
pub mod moving;
mod packs;
pub mod paper;
mod picking;
mod popups;
mod project;
mod questions;
mod replace;
mod review;
mod settings;
pub mod tables;
mod tabs;
mod tasks;
mod tools;

pub use app::*;
pub use callers::{Beside, Since, Users, WhoUses, files_of};
pub use commit::*;
pub use conflicts::*;
pub use files::{FileAct, FileStep, Outcome, Swapped};
pub use layout::*;
pub use leads::*;
pub use log::{BranchRow, LogWindow};
pub use mouse::*;
pub use packs::Part;
pub use popups::*;
pub use project::{Node, ProjectWindow};
pub use replace::Stop;
pub use review::*;
pub use settings::Settings;
pub use tables::{Record, TableView};
pub use tabs::*;
pub use tasks::*;
pub use tools::*;

pub use hexcomb_code as code;
pub use hexcomb_diff as diff;
pub use hexcomb_git as git;
pub use hexcomb_review as notes;
pub use hexcomb_search as search;
pub use hexcomb_tables as reader;
pub use hexcomb_text as text;
pub use hexcomb_tools as langs;
