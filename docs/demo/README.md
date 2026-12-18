# Demo GIF

`docs/assets/filmdash.gif` shows filmdash on a made-up library (empty files
sized with `set_len`, probe data written by hand, nothing from a real
library). It is generated, so it never goes stale when the interface changes:

```powershell
cargo run -q -p filmdash --example demo_frames > frames.jsonl
uv run --with pillow docs/demo/render.py frames.jsonl docs/assets/filmdash.gif
```

- `crates/filmdash/examples/demo_frames.rs` drives the real `App` with a key
  script and prints one rendered terminal frame per step as JSON.
- `render.py` draws each frame with a monospace font (Cascadia Mono, falling
  back to DejaVu Sans Mono) and writes the GIF. The selected row uses a soft
  highlight instead of the terminal's inverted colors, which read badly in a
  GIF.
- The `c` step only shows the start of the Claude session: the example does
  not launch Claude.

Re-render after any change to filmdash's screens and commit the new GIF.
