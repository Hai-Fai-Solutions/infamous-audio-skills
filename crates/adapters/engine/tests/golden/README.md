# Golden fixtures from infamous-audio v0.11.0

Generated once by `capture_v0_11_0.py` against tag `v0.11.0` (the last Python version). The Rust
engine tests compare their renders with these files: `{case}_mix.wav` is the sum of the panned
stems (pan law), `{case}_final.wav` is the mix after finalising (`finalize_mix_bus`).

Known, intended difference: in v0.11.0 an all-mono mix panned to the centre stayed a mono file and
its loudness was measured on one channel. The engine master is always stereo, so the same mix is
measured on two channels (+3 LU). No golden case covers that situation.
