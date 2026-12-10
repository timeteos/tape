# tape-generative-art

Draws a generated square picture from a seed: the picture a tag gets when it
is created. `generate_image(family, seed, size)` gives the same pixels for the
same inputs within one build. Platforms may differ in the last bit of `sin`
and `cos`, so a chaotic family can draw another picture elsewhere; that does
not matter, because the picture is stored once and synced as a file. The
random numbers come from a small PRNG in this crate, and each family draws in
a unit space scaled to `size`, so the picture looks the same at 84 px and
512 px, only sharper. The families that search for good parameters (attractor,
flame) try them on a short run first, then draw once.

Run `cargo run -p tape-generative-art --release --example gallery -- out.png`
for a contact sheet: one row per family, 12 seeds per row.
