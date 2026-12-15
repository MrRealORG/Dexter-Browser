use super::*;
fn setup() -> Runtime {
    let mut rt = Runtime::default();
    rt.register("go", Some("Next"), "").unwrap();
    rt.register("out", Some("0"), "").unwrap();
    rt
}
fn check(src: &str, expected: &str) {
    let mut r = setup();
    r.run(src).unwrap();
    assert_eq!(r.log(), expected)
}
#[test]
fn arithmetic() {
    check(
        "console.log(2+3*4, (2+3)*4, 8/4/2, 17%5, -2*3);",
        "14 20 1 2 -6",
    )
}
#[test]
fn unicode() {
    check(
        "/* ü */ console.log('🎵'.length, '日本'+'語', 'a\\nb'); // x",
        "2 日本語 a\nb",
    )
}
#[test]
fn logic() {
    check(
        "console.log(false && missing(), 0 || 7, !null, 2 == '2', 2 === '2', 9 >= 8 ? 4:6)",
        "false 7 true true false 4",
    )
}
#[test]
fn while_return() {
    check(
        "function total(x){let n=0;while(x>0){n+=x;x--;} return n;}console.log(total(5));",
        "15",
    )
}
#[test]
fn arrow() {
    check(
        "const distance=(a,b)=>a-b; const scale=x=>x*3;console.log(scale(distance(7,4)));",
        "9",
    )
}
#[test]
fn branching() {
    check(
        "let x=0;if(false){x=3;}else{x=2;} {let x=5;x++;}console.log(x++,x);",
        "2 3",
    )
}
#[test]
fn absent() {
    check(
        "console.log(document.getElementById('missing')===null);",
        "true",
    )
}
#[test]
fn closure() {
    let mut r = setup();
    r.run("function make(n){ return () => {n++; document.querySelector('#out').textContent=n;};} document.getElementById('go').onclick=make(0);").unwrap();
    for i in 1..=1024 {
        r.click("go").unwrap();
        assert_eq!(r.edits().next().unwrap().text.unwrap(), i.to_string())
    }
    assert!(r.scopes.len() < 8);
}
#[test]
fn events() {
    let mut r = setup();
    r.run("const b=document.querySelector('#go'); let count=0; function bump(e){count++;console.log(e.type,e.target.id,count);} b.addEventListener('click',bump);b.addEventListener('click',bump);").unwrap();
    r.click("go").unwrap();
    assert_eq!(r.log(), "click go 1")
}
#[test]
fn transaction() {
    let mut r = setup();
    r.run("let n=1; const el=document.getElementById('out'); el.onclick=function(){n++;el.textContent='changed';while(true){}};").unwrap();
    assert!(r.click("out").unwrap_err().contains("step limit"));
    r.run("console.log(n,el.textContent)").unwrap();
    assert_eq!(r.log(), "1 0");
}
#[test]
fn no_ambient_apis() {
    for src in [
        "fetch('x')",
        "eval('1')",
        "process.exit()",
        "window.open('url')",
        "document.querySelector('#go').innerHTML='x'",
        "document.cookie='x'",
        "const a=1;a++;",
    ] {
        assert!(setup().run(src).is_err(), "{src}")
    }
}
#[test]
fn bounded() {
    for src in [
        "(".repeat(4000),
        "+".repeat(1000),
        "1+".repeat(3000) + "1",
        "function f(){f();}f();".into(),
        "let e=document.querySelector('#go');e.onclick=()=>e.onclick();e.onclick();".into(),
        "let s='a';while(true){s+=s;}".into(),
        " ".repeat(32769),
    ] {
        assert!(setup().run(&src).is_err())
    }
}
#[test]
fn malformed() {
    for src in [
        "function x(",
        "/*",
        "'",
        "return;",
        "if(true){",
        "1 = 3;",
        "const a;",
        "let =",
        "(a,b=>",
        "😃",
        "2 2",
    ] {
        assert!(setup().run(src).is_err())
    }
}

#[test]
fn delayed_closure_and_order() {
    let mut r = setup();
    r.run("function wait(x){setTimeout(()=>console.log(x),50);} wait('first');wait('second');")
        .unwrap();
    assert_eq!(r.deadline(), Some(50));
    r.advance(49);
    assert!(!r.fire().unwrap());
    r.advance(50);
    assert!(r.fire().unwrap());
    assert_eq!(r.log(), "first");
    assert!(r.fire().unwrap());
    assert_eq!(r.log(), "second");
    assert_eq!(r.deadline(), None)
}
#[test]
fn interval_cancels_and_skips_backlog() {
    let mut r = setup();
    r.run("let n=0; const t=setInterval(()=>{n++;console.log(n);if(n===2)clearInterval(t);},100);")
        .unwrap();
    r.advance(50000);
    r.fire().unwrap();
    assert_eq!(r.log(), "1");
    assert_eq!(r.deadline(), Some(50100));
    r.advance(50100);
    r.fire().unwrap();
    assert_eq!(r.log(), "2");
    assert_eq!(r.deadline(), None)
}
#[test]
fn timer_errors_and_limits() {
    let mut r = setup();
    assert!(r.run("setTimeout('code',1)").is_err());
    assert!(r.run("while(true){setTimeout(()=>1,0);}").is_err());
    assert_eq!(r.deadline(), None);
    r.run("let t=setTimeout(()=>bad(),0);clearTimeout(t);setInterval(()=>{console.log('bad');while(true){}},0);").unwrap();
    assert_eq!(r.deadline(), Some(16));
    r.advance(16);
    assert!(r.fire().is_err());
    assert_eq!(r.deadline(), None);
    assert_eq!(r.log(), "")
}

#[test]
fn arrays_and_records() {
    check(
        "let name='Cygnus';const a=[{name,weight:3},{name:'Lyra',weight:7},];let b=a; b[1].weight+=2; console.log(a.length,a[0].name,a[1]['weight'],a===b,Array.isArray(a),Object.keys(a[0]).join('/'));",
        "2 Cygnus 9 true true name/weight",
    )
}
#[test]
fn methods_and_inheritance() {
    check(
        "const proto={n:3,bump(x){this.n+=x;return this.n;}};const a=Object.create(proto);a.bump(4);console.log(a.n,proto.n,Object.getPrototypeOf(a)===proto,Object.keys(a).join(','));",
        "7 3 true n",
    )
}
#[test]
fn array_processing() {
    check(
        "const a=[1,2,3,4];let n=0;a.forEach(x=>n+=x);a.push(5,6);const b=a.filter(x=>x%2===1).map((x,i)=>x+i);console.log(b.join(':'),a.pop(),n,b.reduce((v,x)=>v+x,10),a.includes(5));",
        "1:4:7 6 10 22 true",
    )
}
#[test]
fn callbacks_revisit_values_but_skip_appends() {
    check(
        "let a=[1,2];let b=a.map((x,i)=>{a.push(x);a[1]=4;return x;});console.log(b.join(),a.length);",
        "1,4 4",
    )
}
#[test]
fn loop_captures() {
    check(
        "let f=[];for(let i=0;i<4;i++){f.push(()=>i);}console.log(f[0](),f[1](),f[3]());",
        "0 1 3",
    )
}
#[test]
fn reference_cycles_are_collectable() {
    let mut rt = setup();
    rt.run("const el=document.getElementById('go'); el.onclick=()=>{let a={};let b=[a];a.n=b;a.loop=()=>a;};").unwrap();
    for _ in 0..1024 {
        rt.click("go").unwrap();
    }
    assert_eq!(rt.heap.iter().flatten().count(), 0);
    assert!(rt.heap.len() <= 2);
}
#[test]
fn nested_reference_roots_and_rollback() {
    let mut r = setup();
    r.run("function make(n){return {f:()=>n++,x:[5]};} const m=make(1);")
        .unwrap();
    assert!(r.run("m.x[0]=6; m.f(); unknown();").is_err());
    r.run("console.log(m.x[0],m.f(),m.f());").unwrap();
    assert_eq!(r.log(), "5 1 2")
}
#[test]
fn callback_receiver_and_classes() {
    let mut r = setup();
    r.run("let b=document.querySelector('#go');b.onclick=function(){this.classList.add('green');this.classList.toggle('open');this.classList.remove('green'); console.log(this.id,this.classList.contains('open'));};").unwrap();
    r.click("go").unwrap();
    assert_eq!(r.log(), "go true");
    assert_eq!(r.edits().next().unwrap().class, Some("open"));
    r.click("go").unwrap();
    assert_eq!(r.log(), "go false");
}
#[test]
fn computed_method_and_lexical_this() {
    check(
        "const o={score:8,add(x){return ()=>this.score+x;}};const g=o['add'](5);console.log(g());",
        "13",
    )
}
#[test]
fn promises_order() {
    check(
        "let a=[];Promise.resolve(3).then(x=>{a.push(x);return x+1;}).then(y=>{a.push(y);console.log(a.join(','));});queueMicrotask(()=>a.push(2));a.push(1);",
        "1,3,2,4",
    )
}
#[test]
fn promise_chaining() {
    check(
        "Promise.reject('missing').catch(e=>Promise.resolve(e+'!')).then(consoleValue=>console.log(consoleValue));",
        "missing!",
    )
}
#[test]
fn delayed_resolved_values_survive_collection() {
    let mut r = setup();
    r.run("const p=Promise.resolve({n:9});setTimeout(()=>p.then(v=>console.log(v.n)),20);")
        .unwrap();
    r.advance(21);
    r.fire().unwrap();
    assert_eq!(r.log(), "9");
}
#[test]
fn bounded_collections() {
    for src in [
        "let a=[];a.length=10000000;",
        "let a=[];a[7777]=0;",
        "for(;;){}",
        "function f(){queueMicrotask(f);} queueMicrotask(f);",
        "let o={};while(true){o=Object.create(o);}",
        "let a=[0];let s='a';a.length=512;a.join('abcdefghijklmnopqr');",
        "let p=Promise.resolve().then(()=>p);",
        "let a=[,1];",
        "let a={x:};",
        "let a=[];a[0=1;",
        "let a={};a.f=function(){this.f();};a.f();",
    ] {
        assert!(setup().run(src).is_err(), "{src}")
    }
}
#[test]
fn index_key_order() {
    check(
        "const obj={z:1,'02':2,9:3,0:1,2:1,'4294967295':1,'4294967294':2,a:5};obj.z++;console.log(Object.keys(obj).join('/'));",
        "0/2/9/4294967294/z/02/4294967295/a",
    );
}
#[test]
fn deep_recursion_fits_one_mebibyte_stack() {
    // Windows gives the UI thread 1 MiB. Hitting the depth guard must
    // return an error long before the native stack is exhausted.
    let worker = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            let mut r = setup();
            let ok = r.run("function f(n){ return n<=1?1:n*f(n-1); } console.log(f(20));");
            // Unoptimized frames are larger, so debug builds may stop earlier.
            if !cfg!(debug_assertions) || ok.is_ok() {
                ok.unwrap();
                assert_eq!(r.log(), "2432902008176640000");
            }
            let mut r = setup();
            let e = r
                .run("function g(n){ return g(n+1)+1; } g(0);")
                .unwrap_err();
            assert!(e.contains("depth limit"), "{e}");
            let mut r = setup();
            let e = r
                .run("const o={}; o.f=()=>{ try { return [o.f()].map(x=>x)[0]; } finally {} }; o.f();")
                .unwrap_err();
            assert!(e.contains("limit"), "{e}");
        })
        .unwrap();
    worker.join().unwrap();
}
#[test]
fn e003_language_features() {
    check(
        "class A{constructor(n){this.n=n;} get2(){return this.n*2;}} class B extends A{get2(){return super.get2()+1;}} const {n, ...rest}={n:new B(4).get2(), a:1}; console.log(`${n}|${Object.keys(rest)}`, [...'ab'].length, 2**10, null ?? 'd');",
        "9|a 2 1024 d",
    );
    check(
        "let out=[]; for (const [k,v] of new Map([['a',1]])) out.push(k+v); try { null.x; } catch ({name}) { out.push(name); } finally { out.push('f'); } console.log(out.join());",
        "a1,TypeError,f",
    );
    check(
        r#"const s=new Set([3,1,3]); console.log(JSON.stringify({s:[...s], t:'x"y'}), JSON.parse('[1,{"a":null}]')[1].a);"#,
        r#"{"s":[3,1],"t":"x\"y"} null"#,
    );
}
#[test]
fn uncaught_errors_roll_back_and_name_the_value() {
    let mut r = setup();
    let e = r
        .run("document.getElementById('out').textContent='x'; throw new RangeError('too far');")
        .unwrap_err();
    assert_eq!(e, "Uncaught RangeError: too far");
    assert_eq!(r.edits().count(), 0);
    let e = r.run("throw {a:1}").unwrap_err();
    assert_eq!(e, "Uncaught object");
}
#[test]
fn budgets_cannot_be_caught() {
    for src in [
        "try { while(true){} } catch (e) { console.log('caught'); }",
        "function f(){ try { f(); } catch (e) { f(); } } f();",
        "try { let a=[]; while(true) a.push({}); } catch (e) {}",
        "let p=Promise.resolve(); function loop(){ p=p.then(loop); } try { loop(); } catch(e) {}",
    ] {
        let mut r = setup();
        let e = r.run(src).unwrap_err();
        assert!(e.contains("limit"), "{src}: {e}");
        assert_eq!(r.log(), "");
    }
}
#[test]
fn new_collections_are_bounded() {
    for src in [
        "const m=new Map(); for(let i=0;;i++) m.set(i,i);",
        "let s='x'; for(;;) s=s.concat(s);",
        "'ab'.repeat(5000);",
        "'x'.padStart(9000);",
        "JSON.parse('['.repeat(40)+']'.repeat(40));",
        "const a=[]; a.push(a); const b={a}; let deep=b; for(let i=0;i<40;i++) deep={deep}; JSON.stringify(deep);",
        "Array(600);",
        "[...Array(500).fill(1), ...Array(20).fill(2)];",
        "`${'x'.repeat(8000)}${'y'.repeat(800)}`;",
        "let o={}; for(let i=0;;i++) o['k'+i]=i;",
    ] {
        assert!(setup().run(src).is_err(), "{src}")
    }
}
#[test]
fn closures_free_frames_without_captures() {
    let mut r = setup();
    // 600 calls exceed nothing because non-capturing frames are released.
    r.run("function sq(x){ const y=x*x; return y; } let t=0; for(let i=0;i<600;i++){ t+=sq(i); } console.log(t);")
        .unwrap();
    assert_eq!(r.log(), "71820100");
    assert!(r.scopes.len() < 8, "{}", r.scopes.len());
}
#[test]
fn stale_event_objects_are_inert() {
    let mut r = setup();
    r.run("let saved; document.getElementById('go').addEventListener('click', e=>{ saved=e; });")
        .unwrap();
    r.click("go").unwrap();
    r.run("console.log(saved.type, saved.target); saved.preventDefault();")
        .unwrap();
    assert_eq!(r.log(), "undefined undefined");
}
#[test]
fn dispatch_phases_and_document_listeners() {
    let mut r = Runtime::default();
    r.register_child("outer", Some(""), "", None).unwrap();
    r.register_child("inner", Some(""), "", Some("outer"))
        .unwrap();
    assert!(r.register_child("x", None, "", Some("missing")).is_err());
    r.run("let log=[]; const o=document.getElementById('outer'); const i=document.getElementById('inner'); o.addEventListener('ping', e=>log.push('o-capture'), {capture:true}); o.addEventListener('ping', e=>log.push('o-bubble')); i.addEventListener('ping', e=>log.push('i')); document.addEventListener('ping', e=>{ log.push('doc'); console.log(log.join(), e.target.id, e.currentTarget===document); e.preventDefault(); });").unwrap();
    assert!(r.reaches("inner", "ping"));
    assert!(!r.reaches("inner", "pong"));
    assert!(r.dispatch("inner", EventInit::new("ping")).unwrap());
    assert_eq!(r.log(), "o-capture,i,o-bubble,doc inner true");
    let quiet = EventInit {
        bubbles: false,
        cancelable: false,
        ..EventInit::new("ping")
    };
    r.run("log=[];").unwrap();
    assert!(!r.dispatch("inner", quiet).unwrap());
    r.run("console.log(log.join());").unwrap();
    assert_eq!(r.log(), "o-capture,i");
    r.run("i.dispatchEvent(new Event('ping', {bubbles:true}));")
        .unwrap();
    assert!(r.log().starts_with("o-capture,i,o-capture,i,o-bubble,doc"));
}
#[test]
fn e05_regex_budget_is_fatal_and_syntax_errors_are_catchable() {
    let mut r = setup();
    let e = r
        .run("try { /(a+)+$/.test('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab'); } catch (e) { console.log('caught'); }")
        .unwrap_err();
    assert!(e.contains("limit"), "{e}");
    check(
        "try { new RegExp('a('); } catch (e) { console.log(e.name, e instanceof SyntaxError); }",
        "SyntaxError true",
    );
    assert!(setup().run("const r = /(/;").is_err());
}
#[test]
fn e05_regex_division_and_literals() {
    check(
        "let a=8, b=2, g=4; const x = a/b/g; const r=/b/g; console.log(x, r.test('abc'), [1]/1, '6'/2);",
        "1 true 1 3",
    );
    check(
        "const t=`${'a/b'.replace(/\\//, '-')}`; console.log(t, /[/]/.test('/'), /\\d+/.exec('x42')[0]);",
        "a-b true 42",
    );
}
#[test]
fn e05_accessor_recursion_hits_depth_limit() {
    let mut r = setup();
    let e = r
        .run("const o = { get x() { return this.x; } }; try { o.x; } catch (e) { console.log('caught'); }")
        .unwrap_err();
    assert!(e.contains("limit"), "{e}");
}
#[test]
fn e05_array_named_properties_survive_collection() {
    let mut r = setup();
    r.run("var keep = 'k1v'.match(/(\\d)/); keep.extra = {n: 7};")
        .unwrap();
    r.run("console.log(keep.index, keep.extra.n, keep[1], Object.keys(keep).join());")
        .unwrap();
    assert_eq!(r.log(), "1 7 1 0,1,index,input,groups,extra");
}
#[test]
fn e05_selectors_over_registered_elements() {
    let mut r = Runtime::default();
    let add = |r: &mut Runtime,
               key: &str,
               tag: &str,
               attrs: &[(&str, &str)],
               class: &str,
               parent: Option<&str>,
               direct: bool| {
        r.register_element(ElementInit {
            key,
            tag,
            attrs,
            class,
            text: Some("t"),
            parent,
            direct,
        })
        .unwrap()
    };
    add(&mut r, "list", "ul", &[("id", "list")], "menu", None, false);
    add(
        &mut r,
        " n5",
        "li",
        &[("class", "item on"), ("data-k", "a")],
        "item on",
        Some("list"),
        true,
    );
    add(
        &mut r,
        " n7",
        "li",
        &[("class", "item"), ("data-k", "b")],
        "item",
        Some("list"),
        true,
    );
    add(
        &mut r,
        "foot",
        "p",
        &[("id", "foot"), ("lang", "en-GB")],
        "",
        None,
        false,
    );
    r.run(
        "const items = document.querySelectorAll('ul.menu > li.item'); \
         const on = document.querySelector('#list .on'); \
         console.log(items.length, on.tagName, on.id === '', on.getAttribute('data-k'), \
           document.querySelector('[data-k=b]').matches('li:not(x)' === 0 ? 'x' : '.item'), \
           on.closest('ul').id, document.querySelectorAll('li, p[lang|=en]').length, \
           document.getElementById(' n5'), document.querySelector('#list').querySelectorAll('[data-k]').length);",
    )
    .unwrap();
    assert_eq!(r.log(), "2 LI true a true list 3 null 2");
    r.run("document.querySelector('.on').className = 'item';")
        .unwrap();
    assert_eq!(
        r.edits().map(|e| e.id.to_owned()).collect::<Vec<_>>(),
        vec![" n5"]
    );
    let e = r.run("document.querySelector('a:hover');").unwrap_err();
    assert!(e.contains("SyntaxError"), "{e}");
}
#[test]
fn e06_await_resumes_in_a_later_timer_task() {
    let mut r = setup();
    r.run(
        "const sleep = ms => new Promise(res => setTimeout(res, ms)); \
         async function tick() { const el = document.getElementById('out'); \
           for (let i = 1; i <= 3; i++) { await sleep(100); el.textContent = 'step ' + i; } \
           console.log('finished'); return 'ok'; } \
         tick().then(v => console.log('result', v));",
    )
    .unwrap();
    assert_eq!(r.log(), "");
    for i in 1..=3u64 {
        r.advance(i * 100);
        assert!(r.fire().unwrap());
        let edits: Vec<_> = r.edits().map(|e| e.text.unwrap().to_owned()).collect();
        assert_eq!(edits, vec![format!("step {i}")]);
    }
    assert_eq!(r.log(), "result ok");
    assert!(r.deadline().is_none());
}
#[test]
fn e06_await_positions_and_limits() {
    check(
        "async function f(){ const out=[]; out.push(await 1); } f().catch(e => console.log(e.message.startsWith('await is supported')));",
        "true",
    );
    check(
        "async function f(){ await 1; } let n = 0; for (let i = 0; i < 10; i++) f().then(() => n++); Promise.resolve().then(()=>0).then(() => console.log(n));",
        "10",
    );
    let mut r = setup();
    let e = r
        .run("async function f(){ await new Promise(() => {}); } for (let i = 0; i < 80; i++) f();")
        .unwrap_err();
    assert!(e.contains("limit"), "{e}");
    check("const await = 3; console.log(await + 1);", "4");
}
