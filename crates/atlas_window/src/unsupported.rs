//! Platforms without a window yet: the same interface, and no way to get one.

use crate::{Event, Key, WindowConfig, WindowError};
use atlas_gpu::SurfaceSource;
use core::time::Duration;

/// Cannot exist on this platform.
pub enum Window {}

impl Window {
    pub fn open(_: &WindowConfig) -> Result<Self, WindowError> {
        Err(WindowError::Unsupported)
    }
    pub fn poll(&mut self, _: impl FnMut(Event)) {
        match *self {}
    }
    pub fn wait(&mut self, _: Duration) -> bool {
        match *self {}
    }
    pub fn refresh_rate(&self) -> f64 {
        match *self {}
    }
    pub fn size(&self) -> (u32, u32) {
        match *self {}
    }
    pub fn density(&self) -> f64 {
        match *self {}
    }
    pub fn size_in_points(&self) -> (f64, f64) {
        match *self {}
    }
    pub fn is_visible(&self) -> bool {
        match *self {}
    }
    pub fn surface(&self) -> SurfaceSource {
        match *self {}
    }
    pub fn set_title(&mut self, _: &str) {
        match *self {}
    }
    pub fn set_size(&mut self, _: u32, _: u32) {
        match *self {}
    }
    pub fn post_key(&self, _: Key, _: bool) {
        match *self {}
    }
    pub fn post_drag(&self, _: f64, _: f64) {
        match *self {}
    }
    pub fn post_close(&self) {
        match *self {}
    }
}
