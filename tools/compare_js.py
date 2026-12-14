"""Compare our fixed local scripts with Node. No page code or external inputs."""
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CASES = [
    "const z={n:3}; const y=z; y.n++; console.log(z.n,z===y);",
    "const x={a:4,b:5};console.log(Object.keys(x).join('/'));",
    "const x={a:4,9:2,2:3,b:5};console.log(Object.keys(x).join('/'));",
    "const p={a:4}; const child=Object.create(p);child.a++;console.log(child.a,p.a);",
    "const p={n:8,get(){return this.n;}};const o=Object.create(p);o.n=7;console.log(o.get());",
    "const x=[1,2];const y=x;y[0]+=3;console.log(x===y,x[0]);",
    "const q=[1,2,3];q.push(q.pop()*2);console.log(q.join('-'));",
    "let q=[1,2,3];q.length=1;console.log(q.join('/'),q.length);",
    "const a=[];for(let i=0;i<5;i++){a.push(()=>i);}console.log(a[2](),a[4]());",
    "const a={n:5,f(){return ()=>this.n;}};const b=a.f();console.log(b());",
    "console.log('🚀'.length,'π'<'β');",
    "const items=[null,undefined,'x'];console.log(items.join('/'));",
    "let a=0;for(let i=1;i<=8;i++){a+=i;}console.log(a);",
    "let f=x=>v=>v+x;console.log(f(5)(3));",
    "let a=[];Promise.resolve(1).then(x=>a.push(x)).then(()=>console.log(a.join()));queueMicrotask(()=>a.push(3));a.push(2);",
    "Promise.reject('missing').catch(e=>e+'!').then(x=>console.log(x));",
    "Promise.resolve(4).then(x=>Promise.resolve(2*x)).then(x=>console.log(x));",
    "let a={};a.self=a;console.log(a.self===a);",
    "const p=Object.create(null);console.log(Object.getPrototypeOf(p)===null);",
    "let a=[];a.push(a);console.log(a[0]===a);",
    "console.log([0/0].includes(0/0));",
    "console.log(false||7,0&&8,2==='2',4=='4');",
    "let x=1;{let x=8;x++;}console.log(x);",
    "const a=[1,2,3];let total=0;a.forEach((x,i)=>total+=x*i);console.log(total);",
]
for n in range(1,21):
    CASES.extend([
        f"const a=[1,2,{n},-3,0];console.log(a.filter(x=>x>0).map((x,i)=>x*i).join('/'));",
        f"const a=[1,2,{n},-3,0];console.log(a.reduce((x,y)=>x+y,1),a.includes(3));",
        f"let x={n};const p={{get(){{return this.x;}}}};const y=Object.create(p);y.x=x;console.log(y.get()*2%7);",
        f"let x={n};while(x>1){{x-=2;}}console.log(x===0?'even':'odd');",
    ])
# Each program owns its lexical bindings and logs exactly once. Drain jobs
# before moving to the next case. The inputs above are reviewed source.
NODE = """
const fs = require('node:fs');
const scripts = JSON.parse(fs.readFileSync(0,'utf8'));
(async () => {
  for (const source of scripts) {
    Function('"use strict";'+source)();
    await new Promise(resolve=>setImmediate(resolve));
  }
})();
"""
def output(cmd, text):
    return subprocess.run(cmd, cwd=ROOT, input=text, text=True, check=True,
                          stdout=subprocess.PIPE, timeout=120).stdout.splitlines()

if __name__ == "__main__":
    reference = output(["node","-e",NODE], json.dumps(CASES))
    result = output(["cargo","run","--quiet","--release","--locked","--offline",
                     "-p","dexter-js","--example","check_scripts"],"\n".join(CASES)+"\n")
    if len(reference)!=len(CASES) or len(result)!=len(CASES):
        raise SystemExit("Unexpected output count")
    mismatches = 0
    for src,a,b in zip(CASES,reference,result):
        if a!=b:
            print(src, "Node",repr(a),"Dexter",repr(b))
            mismatches+=1
    print(f"{len(CASES)-mismatches}/{len(CASES)} selected local scripts matched Node")
    raise SystemExit(bool(mismatches))
