//! Pure domain model of infamous-audio: projects, stems, regions and tempo maps.
//!
//! Rules (architecture spec, section 1): no I/O, no threads, no serialization, no logging.
//! Errors are returned as values. Types arrive with the sub-projects that need them.
