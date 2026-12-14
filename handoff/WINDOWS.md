# Windows x64 presentation adapter · D07

The engine already owns parsing, layout, scrolling, frame reuse, color conversion and size limits. C-001 implements the event loop and presentation in crates/dexter-window. The following describes its contract. Keep native bindings outside the engine. Document platform dependencies and any necessary unsafe boundary. Preserve the portable headless build.

## Connecting the window

1. Start with fixtures/reader.html or an explicitly selected local fixture. Call dexter_engine::parse_file(path, &Default::default()), handle errors, then Viewport::new(Page::new(doc)). Only open the selected file. On a new load, call replace only after successful parsing.
2. Use device scale one for this first test. Trace actual client pixel sizes and DPI. Never pass a negative size as an unsigned number.
3. Coalesce events until paint. Schedule a paint after a change when needs_update() is true. Block for messages at idle. No continuous render timer.
4. In the paint handler call update() once, handle a RenderError, and present frame() when available. A window expose can require presenting an unchanged frame even when update returns Idle. Acknowledge paint requests on every path, including suspension and errors. On a refused size, wait for a new size rather than repeatedly requesting another repaint.
5. Frame::pixels() is packed top-down RGBA8. When a Windows surface needs BGRA use frame.copy_bgra(&mut bytes, stride). It checks the byte stride and total destination size. Use a top-down 32-bit surface, one reusable buffer and checked sizing from the accepted frame. Alpha is opaque. Do not allocate from an unvalidated resize event. A Scroll update has already moved the engine pixels, so copy the complete frame to a normal host surface. Do not scroll it again.
6. On close, release native resources and drop the Viewport. A borrowed frame cannot outlive the next mutable operation.

| Event | Engine call |
| --- | --- |
| Initial size or resize | view.resize(width, height) |
| Minimize | view.resize(0, 0) and drop host buffers |
| Restore | view.resize(actual_width, actual_height) |
| Wheel | view.wheel(signed_delta, pixels_per_detent) with 120 units per detent, positive up. Honor the user setting |
| Arrows | view.scroll_by(-16) or view.scroll_by(16) |
| Page Up / Down | view.page_step(false, 16) / view.page_step(true, 16) |
| Home / End | view.scroll_to(0) / view.scroll_to(i64::MAX) |
| Expose | Present existing frame when unchanged |

## Running the native check

On an unobstructed Windows desktop, run Check-Dexter.cmd beside Dexter.exe. This launches the program with --self-test and waits for its exit code. Success is 0. It runs a portable rehearsal, then opens the sample window, samples a header pixel, checks expose reuse, resizes and restores, exercises End and Home and minimizes and restores. A dialog describes any detected failure. Keep the window visible throughout. Repeat manual checks afterward. Use Info to read the render counters and DPI. This diagnostic view is not a full developer console.

## Windows checklist

- Test window resizing from 247 to 248 CSS px and back using fixtures/acceptance/standards.html. Compare the same content area with the headless frame. The word six moves. Both widths have two lines.
- On fixtures/acceptance/long.html at 128 × 120 scroll to the bottom, verify the final marker, press Home, then minimize and restore. Verify the correct color channels and row orientation on fixtures/reader.html.
- Exercise negative and high-resolution wheel deltas, a refused size followed by a valid one, and rapid resize. Confirm no stale frame after loading a new file.
- Record the number of paint events and engine updates during 60 idle seconds after a 10-second settle. Test two display scales. Distinguish visible presentation from compilation. Report skipped checks, hardware, Windows version and exact commands. Close without a lingering process.

No Windows execution is claimed by the B-001-Core builder.
