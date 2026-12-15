# Dexter E-006 · Private by default, faster scripts, find and history

Extract the Windows x64 ZIP and launch Dexter.exe. Orbit kit opens automatically. Choose Radio beacon and Dust sensor for 8 kg. Add Survey camera to go over the limit. Clear payload resets the page. F12 shows the log. Open samples/meteor.html and select Run JS for the previous demo.

New in E-006: local scripts can use async functions and await. Use Ctrl+O to open samples/selectors.html and select Run JS. Click stories to mark them read and use the three filters; it uses CSS selectors, getters and setters and regular expressions (E-005).

New in E-004: every HTTPS navigation is private by default. Search and social redirect links go straight to their destination, tracking parameters such as utm_ and fbclid are removed and known tracker hosts are refused. F12 shows the counts. Ctrl+F (or type `find: word` in the address box) highlights matches; F3 and Shift+F3 step through them and Esc clears. Fwd, Alt+Left and Alt+Right move through history.

From E-003: use Ctrl+O to open samples/events.html and select Run JS. Click the four checklist steps or press keys 1 to 4. Request launch is a form submit button. It reports the open steps until all four are done. Reset and the R key clear the list. Only the changed rows repaint.

Use Ctrl+O to open samples/timer.html and select Run JS. Start the ten-second countdown, pause, resume and reset it. Change pages during the countdown. No old timer should update the next document. F5 reloads a local file with scripting off. Only enable [the supported subset](crates/dexter-js/README.md) for files you trust.

Ctrl+L still opens the experimental public HTTPS reader. It does not run scripts. Avoid sensitive links and logins. See [security scope](security/README.md).

## Source build

Install stable Rust and the MSVC C++ build tools on Windows x64. From a fresh Git clone, fetch the locked dependencies once with internet access. The separate offline source ZIP includes those dependencies already.

    cargo fetch --locked

    cargo run --locked --offline --profile desktop -p dexter-window

Cargo's offline option applies to the build. The application only contacts a site after explicit navigation. The engine library itself has no networking. The Linux CLI renders a local file to a PNG with system fonts using the following command.

    cargo run --locked --offline --release -p dexter-window -- fixtures/reader.html reader.png

## Independent review

Test on Windows before accepting this delivery. Run Check-Dexter.cmd beside the portable executable and report any failure text. Compare Times, Arial and Consolas on the samples. Open a simple HTTPS page, follow a relative link, use Back, and check F5 and Sample. Verify rejection of HTTP and handling of DNS errors. Avoid private pages and do not include sensitive URL parameters in reports. Preserve input files and return observations separately. Review [build notes](handoff/BUILD.md) for known limits.
