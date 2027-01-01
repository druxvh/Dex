//! Dex domain logic: protocol, event bus, safety gate and settings.
//!
//! This crate performs no I/O. Every other crate depends on it, so the rules that
//! decide what Dex may do to a computer can be tested without one.

pub mod action;
pub mod apps;
pub mod attention;
pub mod bus;
pub mod clip;
pub mod command;
pub mod differ;
pub mod event;
pub mod geometry;
pub mod instant;
pub mod kill;
pub mod media;
pub mod reading;
pub mod safety;
pub mod scroll;
pub mod sentences;
pub mod settings;
pub mod sound;
pub mod sums;
mod taboo;
pub mod terminal;
pub mod tongue;
pub mod video;
pub mod web;
