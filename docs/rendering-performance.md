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

On both graphics and text terminals, Rust draws startup, draft editing, simple questions,
streaming text, the activity orb, completion times, and the Sessions list
and preview. Sessions draws from the same workbench data as the TypeScript
renderer and releases the Node process when it takes over. Markdown, links,
selection, tools, complex graphemes and other panels can still start Node.
The limits decide which renderer runs. They never truncate the transcript.
Text terminals use the same projection for Braille artwork and colored cells
for the input bar. Returning to a supported view after a turn releases Node.

A static rich view releases Node after five seconds without a chat or panel
redraw. Rust retains the screen, cursor and click targets. The next rich redraw
starts a new renderer, so the first interaction after a pause can take longer.
Pending frames and animations keep the renderer active. Native file navigation
does not restart it when the chat layout stays the same.

Startup draws before registering with the team mailbox. Registration still
finishes before input handling, and the index worker reports the branch.
The Ratatui fallback allocates its screen buffers only when it takes over.
The input texture stores one palette index per pixel because the same grain
offset applies to all three channels. The fixture test checks the decoded
RGB values against the original texture in both themes.

Once chat settles, the file pane can repaint without sending a chat snapshot.
Opening or closing the pane, changing focus and resizing still update the full
layout. Image previews use the [Kitty graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/).
Rust sends the decoded image as a PNG in chunks and discards the upload buffer.
HTML scrolling moves the visible rectangle within that image. An ordinary image
fits the pane, so scrolling it requires no redraw. Changing files, resizing or
hiding a preview invalidates the upload. Terminals without graphics still get
the text and half-block previews.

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

The native fixtures compare exact ANSI rows, control positions and image pixels
with the TypeScript renderer for startup and simple chat. Independent fixtures
check animation pixels. End-to-end tests cover the intro, orange rotation, hover,
replay, input, settings and scrolling. The macOS acceptance test checks
that a simple reply leaves Node stopped, file navigation leaves chat graphics
alone, Sessions and preview stay native, and Settings starts the full renderer.

## Intro measurements on Apple M1 Pro

The intro keeps one depth sample per visible dot. Two scanlines of straight
RGBA feed the PNG encoder at a time. The orb still uses its 36 × 36 buffer.
The tests decode the outgoing PNGs and compare 160 pixel hashes. They limit
the artwork's retained buffers to 2 MiB during the intro and 512 KiB once
settled. Encoder scratch space and the rest of the CLI are measured separately.

A standalone release-mode test compared the artwork module from `7228d6e`
with this implementation on the same Mac. Each run generated 100 frames per
scene at 52 × 26 cells, advancing 110 ms per frame from zero, across Horizon,
Interference, Life and Lorenz. Three interleaved runs per version produced
the following medians.

| Measure for 400 frames | Before | After |
| --- | ---: | ---: |
| Terminal image bytes | 23,967,689 | 6,490,904 |
| Peak RSS of the standalone renderer | 11.59 MiB | 4.77 MiB |
| User CPU time | 1.74 s | 1.73 s |

CPU times overlapped across runs. These figures exclude the terminal emulator,
chat, model calls and display latency.
