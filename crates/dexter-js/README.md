# Dexter JS · E-002

An experimental Rust interpreter for small, trusted inline scripts. The crate uses the standard library, forbids unsafe code and receives a narrow set of element IDs, text and classes. It has no dependency on a desktop, HTML parser or networking stack.

## Try an independent page

Save this as a local HTML file, open it in Dexter with Ctrl+O and select **Run JS**. The button should update the paragraph. F12 shows the latest logged value. Reloading your own file disables scripting.

```html
<!doctype html>
<p id="answer"></p>
<button id="double">Double</button>
<script>
let n = 1;
const result = document.getElementById("answer");
function show() {
    result.textContent = "Value = " + n;
    console.log(n);
}
document.querySelector("#double").addEventListener("click", () => {
    n *= 2;
    show();
});
show();
</script>
```

## New in E-002

Array and object literals, computed keys, methods, this, Object.create, Object.keys, Object.getPrototypeOf, Array.isArray, map, filter, reduce, forEach, join, push, pop, includes, classic for loops and classList. Basic Promise.resolve and reject, then, catch and queueMicrotask share a task budget. Errors roll back the task. No full built-in prototypes or sparse arrays. The traced heap holds 512 objects, arrays up to 512 slots and records up to 128 fields. A task drains up to 128 microtasks. See [heap.rs](src/heap.rs).

## Coverage

- Decimal numbers, single and double quoted strings, booleans, null and undefined. ASCII identifiers. Line and block comments. Basic escapes for quotes, newline, return, tab and backslash.
- Single-binding let, const and simplified var, blocks, if/else, while, functions, return, arrow functions, closures and calls. Use explicit semicolons between statements. Declare functions before calling them.
- Arithmetic, comparison, equality, short circuit logic, conditional expressions, compound assignments, postfix increment and decrement, Number, String and UTF-16 string length.
- getElementById, querySelector for a single #id, id, textContent on empty or single-text-child elements, className, onclick, addEventListener for click, event.type, event.target, event.currentTarget and console.log. Clicks resolve to the nearest registered element. Both event references point there. There is no full event propagation or default form action.
- setTimeout, setInterval, clearTimeout and clearInterval. Pass a function and optional millisecond delay. A single Windows timer wakes the host at the next deadline. Delays are clamped to 16 ms through one day. Suspension skips missed repeats. The timer example counts callbacks and is unsuitable for precision timing.
- Each script runs after parsing. Eligible inline blocks share state in document order. The startup batch commits only after every block succeeds. Click and timer handlers each run in a transaction. Errors roll back that task and failing timers are removed. Text changes are literal. No HTML reparsing occurs. Actual changes rebuild style and layout and repaint the viewport, preserving scroll. Identical values skip rendering.

This is a subset with deliberate differences from ECMAScript. There is no full automatic semicolon insertion, declaration hoisting, var function scope, temporal dead zone, full coercion or number formatting. Unsupported syntax may fail or differ. Modules, template strings, exceptions, new Promise, async/await, fetch, inline event attributes, external scripts and dynamic evaluation are outside E-002. No Test262 conformance claim.

## Code and budgets

[syntax.rs](src/syntax.rs) tokenizes and parses expressions by precedence into an indexed arena. [lib.rs](src/lib.rs) evaluates the arena, stores lexical scope indices, and traces reachable scopes after a successful task. Functions share immutable code. [script.rs](../dexter-window/src/script.rs) owns admission, hit testing, timer scheduling inputs and changes to the engine. Renderer code has no interpreter dependency.

| Limit | E-002 |
| --- | --- |
| Local document | 512 KiB and 8,192 nodes |
| Inline scripts | 16 blocks and 32 KiB total |
| Tokens per script | 8,192 |
| Steps per script, click or timer | 20,000 |
| Syntax and evaluation depth guards | 32 and 48 |
| String size | 8,192 UTF-8 bytes |
| Named elements | 256 unique IDs up to 128 bytes |
| Scope arena | 512 slots, 128 declarations per scope |
| Click listeners | 16 per target plus onclick |
| Pending timers | 32 per document |

These are implementation limits. They do not prove a wall-time or resident memory bound. The interpreter shares the UI process and clones runtime state for rollback. Use only documents you wrote or trust. Keep remote execution disabled pending a real isolation design.
