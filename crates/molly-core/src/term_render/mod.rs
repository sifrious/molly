//! Molly's native terminal renderer: `molly-core render`.
//!
//! Workspace events fold into a [`events::WorkspaceSnapshot`]. A scene draws the snapshot into
//! a [`buffer::FrameBuffer`] of semantic cells through [`scene::derive_frame`], a pure function
//! of its inputs. A [`backend::TerminalBackend`] encodes the cells for a terminal or a pipe.
//! `docs/rust/terminal-renderer.md` describes the design, the scenes and the command.

mod assets;
mod backend;
mod buffer;
pub mod cli;
mod events;
mod navigator;
mod scene;
mod scenes;
mod unicode;
