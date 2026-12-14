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
