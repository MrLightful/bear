const fs = require('fs')
const shots = JSON.parse(fs.readFileSync('chapters.json'))
fs.writeFileSync(
  'Bear.html',
  `<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>Bear • Interactive walkthrough</title>
<style>
body{margin:0;color:#ffead2;background:#191410;font:16px system-ui;min-height:100svh;display:grid;place-items:center}main{width:min(96vw,141vh,1500px)}video{display:block;width:100%;aspect-ratio:16/9;border-radius:14px;background:#ffead2}nav{display:flex;gap:4px;flex-wrap:wrap;margin-top:14px}button{flex:auto;border:none;border-top:3px solid #59412f;padding:12px 6px;background:transparent;color:inherit;font:500 14px system-ui;cursor:pointer}button:hover,button[aria-current=true]{border-color:#ffae62;color:#ffae62}button:focus-visible{outline:2px solid}
</style><main><video controls playsinline aria-label="Bear walkthrough with music and sound effects with on-screen instructions" src="data:video/mp4;base64,${fs.readFileSync('Bear.mp4').toString('base64')}"></video><nav aria-label="Jump to a chapter"></nav></main>
<script>const v=document.querySelector('video'),nav=document.querySelector('nav'),steps=${JSON.stringify(shots)}
steps.forEach(([at,title,note])=>{let b=document.createElement('button');b.textContent=title;b.title=note;b.onclick=()=>{v.currentTime=at;v.play()};nav.append(b)})
v.ontimeupdate=()=>Array.from(nav.children).forEach((b,i)=>b.setAttribute('aria-current',i===steps.findLastIndex(([at])=>v.currentTime>=at)))</script></html>`,
)
