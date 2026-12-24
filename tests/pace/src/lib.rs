//! A phone that is only computed, to judge what chooses the quality of pictures. No GPU, no clock and
//! no window: a flight of minutes takes a millisecond, and comes out the same on every machine.
//!
//! What is real: the camera, its flights and the eyes, which are the engine's own, and the controller.
//! What is a model: the phone, with its GPU, governor, heat and display. It is good for comparing one
//! controller with another. It promises nothing about any phone (docs/parts/pace.md).
#![forbid(unsafe_code)]

pub mod flights;
pub mod phone;
pub mod score;
pub mod today;
