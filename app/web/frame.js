// Prepare a report document for the sandboxed viewer frame: decode it, drop its own scripts, block every network
// request with a CSP (the report stays on this computer, and its images or fonts cannot call out), and inject a
// small stylesheet + script that outlines tagged facts and reports clicks to the page by ordinal. Ordinals follow
// the engine's `ord`: ix:nonFraction / ix:nonNumeric / ix:fraction elements in document order.

const IX_NS = ['http://www.xbrl.org/2013/inlineXBRL', 'http://www.xbrl.org/2008/inlineXBRL'];

const CSP = "default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; font-src data:; script-src 'unsafe-inline'";

const STYLE = `
[data-cf-ord]{outline:1px solid rgba(23,40,74,.28);outline-offset:1px;cursor:pointer;transition:background-color .12s}
[data-cf-ord]:hover{background-color:rgba(23,40,74,.09)!important;outline-color:rgba(23,40,74,.7)}
[data-cf-ord].cf-err{outline:1.5px solid #a8261c;background-color:rgba(168,38,28,.06)}
[data-cf-ord].cf-sel{outline:2px solid #17284a!important;outline-offset:2px;background-color:rgba(23,40,74,.14)!important}
[data-cf-ord].cf-err.cf-sel{outline-color:#a8261c!important}
[data-cf-ord] [data-cf-ord]{outline-offset:-1px}
`;

const SCRIPT = `(function(){
var NS=${JSON.stringify(IX_NS)};var NAMES={nonfraction:1,nonnumeric:1,fraction:1};
var pre={};var root=document.documentElement;
for(var i=0;i<root.attributes.length;i++){var a=root.attributes[i];if(a.name.indexOf('xmlns:')===0&&NS.indexOf(a.value)>=0)pre[a.name.slice(6).toLowerCase()]=1;}
function isFact(el){var ln=el.localName||'';var p=ln.indexOf(':');
 if(el.namespaceURI&&NS.indexOf(el.namespaceURI)>=0)return !!NAMES[ln.toLowerCase()];
 if(p>0)return !!pre[ln.slice(0,p).toLowerCase()]&&!!NAMES[ln.slice(p+1).toLowerCase()];
 return false;}
var all=document.getElementsByTagName('*');var facts=[];
for(var j=0;j<all.length;j++){if(isFact(all[j])){all[j].setAttribute('data-cf-ord',facts.length);facts.push(all[j]);}}
var sel=null;var fit=false;var natural=0;
function applyFit(){root.style.zoom='';natural=Math.max(root.scrollWidth,document.body?document.body.scrollWidth:0);
 var z=fit&&natural>innerWidth+4?Math.max(.4,innerWidth/natural):1;root.style.zoom=z===1?'':String(z);
 post({cf:'fit',wide:natural>innerWidth+4,zoom:z});}
window.addEventListener('resize',function(){if(fit)applyFit();});
function post(m){parent.postMessage(m,'*');}
document.addEventListener('click',function(e){var t=e.target;while(t&&t.nodeType===1&&!t.hasAttribute('data-cf-ord'))t=t.parentNode;
 if(t&&t.nodeType===1){e.preventDefault();post({cf:'fact',ord:+t.getAttribute('data-cf-ord')});}
 else{var a=e.target.closest&&e.target.closest('a[href]');if(a&&a.getAttribute('href').charAt(0)!=='#')e.preventDefault();}},true);
document.addEventListener('keydown',function(e){if(e.key==='/'){e.preventDefault();post({cf:'key',key:'/'});}});
window.addEventListener('message',function(e){var m=e.data||{};
 if(m.cf==='select'){if(sel)sel.classList.remove('cf-sel');sel=facts[m.ord]||null;
  if(sel){sel.classList.add('cf-sel');if(m.scroll){var r=sel.getBoundingClientRect();if(r.top<40||r.bottom>innerHeight-40)sel.scrollIntoView({block:'center',inline:'nearest',behavior:m.smooth?'smooth':'auto'});}}}
 if(m.cf==='fit'){fit=!!m.on;applyFit();}
 if(m.cf==='errors'){for(var k=0;k<facts.length;k++)facts[k].classList.remove('cf-err');(m.ords||[]).forEach(function(o){if(facts[o])facts[o].classList.add('cf-err');});}
});
post({cf:'ready',count:facts.length});
applyFit();
})();`;

function sniffEncoding(bytes) {
  const head = new TextDecoder('latin1').decode(bytes.subarray(0, 1024));
  const m = /^\s*<\?xml[^>]*encoding\s*=\s*["']([A-Za-z0-9._-]+)["']/.exec(head) || /<meta[^>]+charset\s*=\s*["']?([A-Za-z0-9._-]+)/i.exec(head);
  return m ? m[1].toLowerCase() : 'utf-8';
}

/** Build the viewer document. Returns {url, xml} — a blob URL to load in the sandboxed frame. */
export function frameDocument(bytes, name) {
  let text;
  try {
    text = new TextDecoder(sniffEncoding(bytes)).decode(bytes);
  } catch {
    text = new TextDecoder('utf-8').decode(bytes);
  }
  text = text.replace(/^\s*<\?xml([^>]*?)encoding\s*=\s*["'][^"']*["']/, '<?xml$1encoding="UTF-8"');
  text = text.replace(/<script\b[^>]*\/>/gi, '').replace(/<script\b[\s\S]*?<\/script\s*>/gi, '');
  // Inline XBRL is XHTML; parse it as XML when it is well formed so the frame's tree matches the engine's.
  let xml = false;
  if (/\.(xhtml|html?)$/i.test(name) && /<html[^>]+xmlns\s*=\s*["']http:\/\/www\.w3\.org\/1999\/xhtml["']/.test(text)) {
    const probe = new DOMParser().parseFromString(text, 'application/xhtml+xml');
    xml = !probe.getElementsByTagName('parsererror').length;
  }
  const cdata = (s) => (xml ? `/*<![CDATA[*/${s}/*]]>*/` : s);
  const meta = xml ? `<meta http-equiv="Content-Security-Policy" content="${CSP}"/>` : `<meta http-equiv="Content-Security-Policy" content="${CSP}">`;
  const tail = `<style>${cdata(STYLE)}</style><script>${cdata(SCRIPT)}</script>`;
  const headOpen = /<head\b[^>]*>/i.exec(text);
  if (headOpen) text = text.slice(0, headOpen.index + headOpen[0].length) + meta + text.slice(headOpen.index + headOpen[0].length);
  else text = meta + text;
  const bodyClose = text.search(/<\/body\s*>(?![\s\S]*<\/body\s*>)/i);
  if (bodyClose >= 0) text = text.slice(0, bodyClose) + tail + text.slice(bodyClose);
  else {
    const htmlClose = text.search(/<\/html\s*>(?![\s\S]*<\/html\s*>)/i);
    text = htmlClose >= 0 ? text.slice(0, htmlClose) + tail + text.slice(htmlClose) : text + tail;
  }
  const blob = new Blob([text], { type: xml ? 'application/xhtml+xml' : 'text/html' });
  return { url: URL.createObjectURL(blob), xml };
}
