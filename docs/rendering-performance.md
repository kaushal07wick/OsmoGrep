# Rendering performance notes

The UI must keep the approved animation, colors, text, selection and terminal
behavior. A faster benchmark that drops content or changes the artwork is not
an optimization of the same product.

## Lessons from Mitchell Hashimoto and Ghostty

Reviewed on 2026-12-21. X's profile page was unavailable to the research tool;
individual posts were available through public mirrors. The linked Ghostty
commit and Mitchell's own technical writing provide primary references.

- [November throughput post](https://www.teapawt.net/mitchellh/status/2117666380380274955):
  avoid unnecessary copies and widening of text, process style changes together,
  and size allocations from observed use. These are terminal-emulator results,
  not speedups measured in OsmoGrep.
- [Follow-up on benchmark limits](https://www.teapawt.net/mitchellh/status/2117667382605005263):
  plain-text PTY throughput can hit a kernel limit while mixed styled output
  still has room to improve. A `cat` result does not establish typing latency.
- [Image render-state change](https://github.com/ghostty-org/ghostty/commit/17bc3e94a77edc650913d7627c92e3253e15d177):
  retain derived image placement state and update changed rows instead of
  rescanning the entire viewport. The commit reports a faster incremental case
  and a slower full-redraw case; measure both.
- [Architecture and Zig patterns](https://mitchellh.com/writing/ghostty-and-useful-zig-patterns):
  separate terminal IO from drawing, use compact data representations, and test
  every supported implementation. The implementation language alone does not
  establish performance.

## Application to OsmoGrep

OsmoGrep writes text and Kitty graphics to a terminal. Ghostty owns font shaping,
the GPU and PTY parsing; copying its GPU renderer or PTY read loop into this TUI
would solve a different problem.

The current migration draws the approved empty-session UI in Rust, including
paper and provider graphics. It retains generated static pixels and one current
artwork frame. Unsupported views start the existing Node renderer, which stays
alive for that session. This removes that process from eligible startup views,
not from the whole coding session.

The remaining work to measure is:

1. Reduce full history copies, JSON packets and repeat transcript layout when
   only an animation frame or cursor changes. Keep every log and edit available.
2. Separate changed text, image pixels and image placement. Avoid work on static
   regions while preserving redraws after resize, selection, overlays and splits.
3. Port additional views only with equivalent text, pixels and interaction
   checks; keep Unicode and unsupported-terminal fallbacks intact.
4. Compare startup, first interaction, streaming, scrollback, resize and settled
   idle separately. Record CPU, process-tree RSS, terminal bytes and input echo.
   RSS sums shared pages; it is not PSS or a complete UI-overhead measurement.

The native startup fixtures compare exact ANSI rows and image pixels with the
approved TypeScript renderer. The independent artwork fixtures check animation
pixels. End-to-end acceptance also checks morph settlement, orange rotation,
hover, replay, input, settings, scrolling and the transition into conversation.
No assembly or new dependency is justified before these larger costs are gone.
