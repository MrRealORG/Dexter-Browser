from pathlib import Path
from PIL import Image
import subprocess as sp, textwrap,re
d=Path(__file__).resolve().parent
def run(s,*args,w=240,h=120,code=0):
 p=sp.run(['target/release/examples/render','--width',str(w),'--height',str(h),*args,'-'],input=s,text=True,capture_output=True,timeout=8)
 print(p.stdout,p.stderr, 'exit',p.returncode)
 assert p.returncode==code
 return p.stdout
f=Path('fixtures/acceptance')
s=(f/'standards.html').read_text()
for w in [128,240,247,248]:
 file=d/f'{w}.png'
 o=run(s,'--lines','--resize-check',str(248 if w!=248 else 247),'--out',str(file),w=w)
 lines=textwrap.wrap('one two three four five six seven eight',(w-32)//8)
 assert 'lines-joined: '+' / '.join(lines)+'\n' in o and 'frame restored: byte-identical' in o
 im=Image.open(file).convert('RGBA')
 assert im.size==(w,120)
 green={(x,y) for x in range(w) for y in range(120) if im.getpixel((x,y))==(16,106,85,255)}
 assert green=={(x,y) for x in range(16,w-16) for y in range(16,32)}
 assert im.getpixel((4,4))==(255,255,255,255)
 for i in range(len(lines)):
  assert (20,35,50,255) in im.crop((16,32+i*16,w-16,48+i*16)).getdata()
assert '#8630ee' in run(s.replace('106a55','8630ee'),'--sample','20,20').lower()
run(s,'--max-surface-bytes','100','--digest',code=1)
t=(f/'long.html').read_text()
for amt in ['max','999999']:
 o=run(t,'--scroll',amt,'--out',str(d/(amt+'.png')),'--stats',w=128)
 assert 'scroll_y: 2504' in o and '61440 bytes' in o
assert (d/'max.png').read_bytes()==(d/'999999.png').read_bytes()
t='<!doctype html><style>body{margin:0} div{height:100000px;background:#112233}</style><div></div>'
o=run(t,'--scroll','max','--stats','--sample','600,400',w=1920,h=1080)
assert '8294400 bytes' in o and '#112233' in o and '98920' in o
bad=[]
for name,attr,expected in [('css','','#ff0000'),('print','media="print"','#0000ff'),('plain','type="text/plain"','#0000ff'),('screen','media="screen"','#ff0000')]:
 t='<!doctype html><style>body{background-color:#0000ff}</style><style '+attr+'>body{background-color:#ff0000}</style><body>Hi</body>'
 (d/(name+'.html')).write_text(t)
 o=run(t,'--sample','0,0','--diagnostics')
 if expected not in o:bad.append(name)
print('unexpected style results',bad)
raise SystemExit(bool(bad))
