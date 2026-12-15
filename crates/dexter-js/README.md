# Dexter JS · E-006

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

## New in E-006

- **Async functions.** `async function`, async arrows, async object and class methods (static included) return promises. `await` works as a whole expression statement, a declaration initializer (destructuring included), the right side of a plain assignment or a return value, inside blocks, `if`, `while`, `do`/`while`, `for`, `for…of`, `for…in`, labels, `break`/`continue` and `try`/`catch`/`finally` at any depth. The body runs on an explicit statement stack, so an await parks the call until its promise settles, possibly in a later timer task. Microtask order matches Node for the compared cases. An await nested inside a larger expression, such as a call argument, rejects the call's promise with a clear message. At most 64 calls may be parked at once. `console.log` can be passed as a function value.

## New in E-005

- **Regular expressions.** Literals and `RegExp(pattern, flags)` with flags `d g i m s u y`, character classes, `\d \w \s \b` and their negations, greedy and lazy quantifiers, capturing, non-capturing and named groups, back references, lookahead and lookbehind. `test`, `exec`, `lastIndex`, `source`, `flags`, and the string methods `match`, `matchAll`, `search`, `replace`, `replaceAll` and `split` with `$1`, `$<name>`, `$&`, `` $` ``, `$'` and `$$` substitutions or a replacer function. Match arrays carry `index`, `input` and `groups`. Matching runs over UTF-16 code units with a fixed step budget, so a catastrophic pattern ends the task instead of hanging the page.
- **Getters and setters** in object literals and classes, including static and computed names and `super` access. Spread, `Object.assign`, `Object.values`, `Object.entries` and `JSON.stringify` read through getters. `console.log` shows `[Getter]`, `[Setter]` and class names as Node does.
- **Selectors.** `querySelector`, `querySelectorAll`, `matches` and `closest` on the document and elements accept type, universal, `#id`, `.class` and attribute selectors (`[a]`, `=`, `~=`, `|=`, `^=`, `$=`, `*=`, with the `i` flag), descendant and child combinators and selector lists. `getAttribute`, `hasAttribute`, `tagName` and `localName` read what the host registered. The host registers every element with an id, then elements with a class, name or data attribute while room remains in the element budget.

## New in E-003

- **Syntax.** Template literals, automatic semicolon insertion, hex, octal, binary, exponent and separated numbers, Unicode escapes, `let`/`const` lists, function-scoped `var`, function hoisting, labels, `break`/`continue`, `do`/`while`, `for…of`, `for…in`, `switch`, `try`/`catch`/`finally`, `throw`, classes with `extends`, `super`, constructors, methods, static members and public fields, `new`, `typeof`, `void`, `delete`, `in`, `instanceof`, prefix and postfix updates, exponent, bitwise and shift operators, logical assignment, `??`, optional chaining with short-circuit, comma, spread, rest parameters, default parameters and array and object destructuring in declarations, parameters, loops and assignments.
- **Library.** JavaScript number formatting, `toFixed`, `toPrecision`, `toString(radix)`, `toLocaleString` (en-US grouping), `parseInt`, `parseFloat`, `isNaN`, `isFinite`, `Number.*` checks and constants, `Math`, 30 string methods, 30 array methods including stable `sort`, `Object.keys/values/entries/assign/fromEntries/is`, `JSON.stringify` and `JSON.parse`, `Map`, `Set`, `Error` types, `new Promise`, `finally`, `Promise.all/allSettled/race/any`, `call`, `apply`, `bind` and Node-style `console.log` formatting.
- **DOM events.** `addEventListener` with capture and once options, `removeEventListener`, `on<type>` properties, capture, target and bubble phases along registered ancestors to the document, `stopPropagation`, `stopImmediatePropagation`, `preventDefault`, `defaultPrevented`, `eventPhase`, `currentTarget`, `dispatchEvent(new Event(…))`, `element.click()`, `closest` and `matches` (selectors since E-005), `contains` and `parentElement`. The host delivers click, keydown (focused element, then document) and submit for a submit button inside a registered form. A local form has no default action.
- **Safety.** Errors thrown by scripts are catchable. Step, depth, heap, scope and size limits are not. A native stack budget backs the depth limit, so debug builds and 1 MiB Windows threads cannot overflow. Non-capturing call and block frames are released when control leaves them.

The comparison corpus in [tools/data/js-corpus.txt](../../tools/data/js-corpus.txt) holds the reviewed cases. `python3 tools/compare_js.py` runs them and the E-002 cases against Node.

## Coverage and differences

Deliberately absent: private class members, `Object.defineProperty`, pseudo-classes and sibling combinators in selectors, `setAttribute`, generators, `await` inside larger expressions and in loop headers, top-level `await`, modules, tagged templates, `Symbol`, iterators beyond arrays, strings, `Map` and `Set` (array `keys()`, `values()` and `entries()` return arrays), sparse array literals, `Object.freeze`, `Date`, `eval`, `Function`, `fetch`, inline event attributes and external scripts. `Math.random` is a deterministic per-page generator and is never cryptographic. Stored event objects are inert after their dispatch. `window` is not defined. Text changes remain literal and only reach a leaf element with at most one text child. There is no Test262 conformance claim.

Earlier coverage notes from E-002 still apply. Each script runs after parsing, eligible inline blocks share state in document order, the startup batch commits only after every block succeeds, and every event or timer task is a transaction that rolls back on error.

## Code and budgets

[syntax.rs](src/syntax.rs) tokenizes and parses expressions by precedence into an indexed arena. [builtins.rs](src/builtins.rs) holds the standard library and [heap.rs](src/heap.rs) the object heap, collections, promises and the collector. [lib.rs](src/lib.rs) evaluates the arena, stores lexical scope indices, and traces reachable scopes after a successful task. Functions share immutable code. [script.rs](../dexter-window/src/script.rs) owns admission, hit testing, timer scheduling inputs and changes to the engine. Renderer code has no interpreter dependency.

| Limit | E-003 |
| --- | --- |
| Local document | 512 KiB and 8,192 nodes |
| Inline scripts | 16 blocks and 32 KiB total |
| Tokens per script | 8,192 |
| Steps per script, event or timer | 50,000 (E-002: 20,000) |
| Syntax and evaluation depth guards | 32 and 320 frames, plus 512 KiB of native stack |
| String size | 8,192 UTF-8 bytes |
| Named elements | 256 unique IDs up to 128 bytes |
| Heap | 4,096 objects. Arrays, maps and sets up to 512 entries, records up to 256 fields |
| Scope arena | 2,048 slots, 256 declarations per scope |
| Event listeners | 32 per target plus one handler per event type |
| Nested event dispatch | 64 per task |
| Microtasks | 256 jobs per task |
| Pending timers | 32 per document |

These are implementation limits. They do not prove a wall-time or resident memory bound. The interpreter shares the UI process and clones runtime state for rollback. Use only documents you wrote or trust. Keep remote execution disabled pending a real isolation design.
