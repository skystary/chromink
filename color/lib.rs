//! Colour management shared by the PDF interpreter and the image decoders.
//!
//! [`pdf`] parses PDF colour spaces (device, ICCBased, Indexed, Separation,
//! DeviceN, CalRGB, Lab) and converts them to sRGB; [`pixel`] does the same for
//! raw decoder samples (gray, RGB, CMYK, embedded ICC); [`function`] and
//! [`cache`] are the PDF function and object-cache primitives those colour
//! spaces depend on. The vendored PDF interpreter only keeps PDF semantics and
//! rendering, and calls into this crate for all colour work.
#![forbid(unsafe_code)]
// The PDF colour/function machinery is public for the vendored interpreter;
// some helpers are only reachable from that dependent crate.
#![allow(dead_code)]

pub mod cache;
pub mod function;
pub mod pdf;
pub mod pixel;

#[cfg(test)]
mod tests;
