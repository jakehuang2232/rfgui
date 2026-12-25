// Launch a fresh Chrome profile and exercise browser focus with CDP key events.
// The WASM build is served only on loopback.
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { readFile, writeFile, mkdtemp, rm } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { tmpdir } from 'node:os';

const directory = resolve(process.argv.slice(2).find(arg => !arg.startsWith('--')) || 'target/browser-focus');
const assets = process.argv.includes('--assets') ?
  (await import('./test-browser-assets.mjs')).assetFixture(directory) : null;
const executable = process.env.CHROME_BIN || (process.platform === 'darwin'
  ? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
  : 'google-chrome');
const index = (module = "rfgui", fonts = []) => `<!doctype html><meta charset="utf-8"><title>Starting</title>
<button id="before">Before</button>
<canvas id="app-canvas" data-rfgui-semantics tabindex="0" style="width:340px;height:280px"></canvas>
<button id="after">After</button>
<script type="module">
globalThis.__RFGUI_BOOT__ = {hideBootOverlay(){globalThis.ready = true}};
addEventListener("error", e => globalThis.failure = e.error?.stack || e.message);
addEventListener("unhandledrejection", e => globalThis.failure = String(e.reason));
const original = console.error;
console.error = (...args) => { globalThis.lastError = args.join(" "); original(...args); };
globalThis.__RFGUI_FONT_URLS__ = ${JSON.stringify(fonts)};
const {default: init} = await import("/${module}.js");
await init();
</script>`;
const server = createServer(async (request, response) => {
  try {
    if (assets && await assets.serve(request.url, response, index)) return;
    if (request.url === '/') { response.setHeader('content-type', 'text/html'); response.end(index('rfgui', ['/focus-font.ttf'])); return; }
    if (request.url === '/focus-font.ttf') {
      response.setHeader('content-type', 'font/ttf');
      response.end(await readFile(new URL('../examples/assets/NotoSans-Regular.ttf', import.meta.url)));
      return;
    }
    const files = { '/rfgui.js': 'text/javascript', '/rfgui_bg.wasm': 'application/wasm' };
    if (!files[request.url]) { response.writeHead(404).end(); return; }
    response.setHeader('content-type', files[request.url]);
    response.end(await readFile(join(directory, request.url.slice(1))));
  } catch (error) { response.writeHead(500).end(String(error)); }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const profile = await mkdtemp(join(tmpdir(), 'rfgui-browser-acceptance-'));
const browser = spawn(executable, [
  '--headless=new', `--user-data-dir=${profile}`, '--remote-debugging-port=0',
  '--no-first-run', '--no-default-browser-check', '--disable-background-networking',
  '--disable-component-update', 'about:blank',
], { stdio: ['ignore', 'ignore', 'pipe'] });
let launchError;
browser.on('error', error => { launchError = error; });
let stderr = '';
browser.stderr.on('data', chunk => { stderr = (stderr + chunk).slice(-1_000_000); });
let socket;
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
try {
  let port;
  for (let attempt = 0; attempt < 100; attempt++) {
    if (launchError) throw launchError;
    if (browser.exitCode !== null) throw new Error(`Chrome exited ${browser.exitCode}: ${stderr}`);
    try { port = (await readFile(join(profile, 'DevToolsActivePort'), 'utf8')).trim().split('\n'); break; }
    catch { await pause(100); }
  }
  if (!port) throw new Error('Chrome debugging endpoint did not start');
  socket = new WebSocket(`ws://127.0.0.1:${port[0]}${port[1]}`);
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  let nextId = 0;
  const pending = new Map();
  socket.onmessage = ({data}) => {
    const message = JSON.parse(data);
    if (!message.id) return;
    const request = pending.get(message.id);
    if (!request) return;
    clearTimeout(request.timer); pending.delete(message.id);
    if (message.error) request.reject(new Error(JSON.stringify(message.error)));
    else request.resolve(message.result);
  };
  const call = (method, params = {}, sessionId) => new Promise((resolve, reject) => {
    const id = ++nextId;
    const timer = setTimeout(() => { pending.delete(id); reject(new Error(`CDP timeout: ${method}`)); }, 15000);
    pending.set(id, {resolve, reject, timer});
    socket.send(JSON.stringify({id, method, params, ...(sessionId ? {sessionId} : {})}));
  });
  const version = await call('Browser.getVersion');
  const { targetId } = await call('Target.createTarget', { url: `http://127.0.0.1:${server.address().port}/` });
  const { sessionId } = await call('Target.attachToTarget', { targetId, flatten: true });
  const evaluate = async expression => {
    const read = await call('Runtime.evaluate', {expression, returnByValue: true}, sessionId);
    if (read.exceptionDetails) throw new Error(JSON.stringify(read.exceptionDetails));
    return read.result.value;
  };
  const state = () => evaluate(`({ready:!!globalThis.ready, target:document.activeElement?.id,
    title:document.title, failure:globalThis.failure, detail:globalThis.lastError})`);
  for (let attempt=0; attempt<300; ++attempt) {
    const current = await state();
    if (current.failure || attempt === 299) throw new Error(JSON.stringify(current));
    if (current.ready) break;
    await pause(100);
  }
  await evaluate('document.getElementById("before").focus()');
  const steps = [];
  const accessibility = [];
  await call('Accessibility.enable', {}, sessionId);
  async function checkTree(stage, expected, absent = []) {
    // Inspect Chrome's computed accessibility tree after the next committed
    // frame. DOM attributes alone cannot demonstrate platform exposure.
    for (let attempt = 0; attempt < 80; ++attempt) {
      const {nodes} = await call('Accessibility.getFullAXTree', {}, sessionId);
      const tree = nodes.filter(node => !node.ignored).map(node => ({
        role: node.role?.value, name: node.name?.value, value: node.value?.value,
        disabled: node.properties?.some(p => p.name === 'disabled' && p.value.value),
      }));
      const matches = ([role, name, state]) => tree.some(node =>
          node.role === role && node.name === name &&
          Object.entries(state ?? {}).every(([key,value]) => node[key] === value));
      if (expected.every(matches) && !absent.some(matches)) {
        accessibility.push({stage, tree});
        return;
      }
      if (attempt === 79) throw new Error(JSON.stringify({stage, expected, absent, tree}));
      await pause(30);
    }
  }
  const fields = [['textbox','Name'],['textbox','Email'],['textbox','Disabled',{disabled:true}]];
  await checkTree('fields', fields);
  async function tab(reverse, target, title) {
    // Clear the previous witness so a stale title cannot satisfy a step.
    await evaluate("document.title = 'No field event'");
    for (const type of ['rawKeyDown', 'keyUp']) {
      await call('Input.dispatchKeyEvent', {type, key:'Tab', code:'Tab', windowsVirtualKeyCode:9,
        modifiers: reverse ? 8 : 0}, sessionId);
    }
    const actual = await state();
    steps.push(actual);
    if (actual.failure || actual.target !== target || (actual.title !== (title ?? 'No field event'))) {
      throw new Error(JSON.stringify({expected:{target, title},steps}));
    }
  }
  await tab(false, 'app-canvas');
  await tab(false, 'app-canvas', 'Name');
  await tab(false, 'app-canvas', 'Email');
  await tab(false, 'after');
  await tab(true, 'app-canvas');
  await tab(true, 'app-canvas', 'Email');
  await tab(true, 'app-canvas', 'Name');
  await tab(true, 'before');
  // DOM composition events exercise the canvas adapter, not a system IME.
  await tab(false, 'app-canvas');
  await tab(false, 'app-canvas', 'Name');
  const composition = [];
  async function checkComposition(expression, expected) {
    await evaluate(`(() => {
      document.title = 'No field event';
      const canvas = document.getElementById('app-canvas');
      const send = (kind, data) => canvas.dispatchEvent(new CompositionEvent('composition' + kind, {data, bubbles:true}));
      ${expression}
    })()`);
    const actual = await state();
    composition.push(actual);
    if (actual.failure || actual.target !== 'app-canvas' || actual.title !== expected) {
      throw new Error(JSON.stringify({expression, expected, composition}));
    }
  }
  await checkComposition("send('start',''); send('update','注')", 'No field event');
  await checkComposition("document.getElementById('before').focus(); canvas.focus()", 'No field event');
  await checkComposition("send('end','注')", 'No field event');
  await checkComposition("send('start',''); send('update','音'); send('end','音')", 'Name length 1');
  await tab(false, 'app-canvas', 'Email');
  await checkComposition("send('end','音')", 'No field event');
  const [preedit, word, lastPreedit, last] = process.argv.includes('--zh-only')
    ? ['ㄓㄨˋ', '注音', 'ㄗ', '字']
    : ['にほん', '日本', 'ご', '語'];
  await checkComposition(`send('start',''); send('update','${preedit}'); send('update','${word}')`, 'No field event');
  await checkComposition(`send('end','${word}')`, 'Email length 2');
  await checkComposition(`send('start',''); send('update','${lastPreedit}'); send('end','')`, 'No field event');
  await checkComposition(`send('start',''); send('update','${lastPreedit}'); send('end','${last}')`, 'Email length 3');
  const edited = [['textbox','Name',{value:'音'}],['textbox','Email',{value:word + last}]];
  await checkTree('composed', edited);
  // The page uses the primary key of the system it runs on.
  async function focusName(modifier) {
    await evaluate("document.title = 'No field event'");
    for (const type of ['rawKeyDown', 'keyUp']) {
      await call('Input.dispatchKeyEvent', {
        type, key:'k', code:'KeyK', windowsVirtualKeyCode:75, modifiers:modifier
      }, sessionId);
    }
    await expectModalFocus('focus Name', 'Name');
    await tab(false,'app-canvas','Email');
  }
  await focusName(process.platform === 'darwin' ? 4 : 2);
  await checkTree('shortcut focus', edited);
  // Opening and closing require an RSX commit. Wait for the actual focus
  // notification, without relying on a specific GPU frame duration.
  async function modalKey(key, code, expected) {
    await evaluate("document.title = 'No field event'");
    for (const type of ['rawKeyDown', 'keyUp']) {
      await call('Input.dispatchKeyEvent', {type, key, code:key, windowsVirtualKeyCode:code}, sessionId);
    }
    await expectModalFocus(key, expected);
  }
  async function expectModalFocus(key, expected) {
    for (let attempt = 0; attempt < 100; ++attempt) {
      const actual = await state();
      if (actual.failure || actual.target !== 'app-canvas') throw new Error(JSON.stringify(actual));
      if (actual.title === expected) {
        steps.push(actual);
        return;
      }
      await pause(30);
    }
    throw new Error(JSON.stringify({key,expected,actual:await state()}));
  }
  await modalKey('F2',113,'Back');
  await checkTree('modal', [['dialog','Keyboard help'],['button','Back'],['button','Done']], fields);
  // The underlying form must not switch the active dialog on F4.
  for (const type of ['rawKeyDown', 'keyUp']) {
    await call('Input.dispatchKeyEvent', {type, key:'F4', code:'F4', windowsVirtualKeyCode:115}, sessionId);
  }
  await checkTree('shortcut scope', [['dialog','Keyboard help']], [['dialog','Controls']]);
  await tab(true,'app-canvas','Done');
  await tab(false,'app-canvas','Back');
  // Click the page margin outside the dialog but inside the canvas. If
  // focus leaked to the page, forward Tab would start over at Back.
  const point = await evaluate(`(() => {
    const rect = document.getElementById('app-canvas').getBoundingClientRect();
    return { x: rect.left + 8, y: rect.top + 8 };
  })()`);
  for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) {
    await call('Input.dispatchMouseEvent', {
      type, ...point, button:type === 'mouseMoved' ? 'none' : 'left',
      buttons:type === 'mousePressed' ? 1 : 0, clickCount:type === 'mouseMoved' ? 0 : 1
    }, sessionId);
  }
  await tab(false,'app-canvas','Done');
  await modalKey('Escape',27,'Email');
  await modalKey('F2',113,'Back');
  await tab(false,'app-canvas','Done');
  const enter = {key:'Enter', code:'Enter', windowsVirtualKeyCode:13};
  await call('Input.dispatchKeyEvent', {type:'rawKeyDown', ...enter}, sessionId);
  await expectModalFocus('Enter','Email');
  await call('Input.dispatchKeyEvent', {type:'keyUp', ...enter}, sessionId);
  await modalKey('F2',113,'Back');
  const space = {key:' ', code:'Space', windowsVirtualKeyCode:32};
  for (const autoRepeat of [false, true]) {
    await call('Input.dispatchKeyEvent', {type:'rawKeyDown', ...space, autoRepeat}, sessionId);
    await pause(120);
    const held = await state();
    if (held.failure || held.target !== 'app-canvas' || held.title !== 'Back') {
      throw new Error(JSON.stringify({spaceHeld:true, autoRepeat, held}));
    }
    steps.push(held);
  }
  await call('Input.dispatchKeyEvent', {type:'keyUp', ...space}, sessionId);
  await expectModalFocus('Space','Email');

  // Read the committed field values through the component's Apply callback.
  const press = async (key, code) => {
    for (const type of ['rawKeyDown', 'keyUp']) {
      await call('Input.dispatchKeyEvent', {type, key, code:key, windowsVirtualKeyCode:code}, sessionId);
    }
  };
  await modalKey('F4',115,'Quantity');
  await checkTree('controls', [['dialog','Controls'],['spinbutton','Quantity'],['slider','Volume',{value:25}],['combobox','Mode'],['button','Apply']], fields);
  await press('ArrowUp',38);
  await tab(false,'app-canvas','Volume');
  await press('ArrowRight',39);
  await tab(false,'app-canvas','Mode');
  await press('Enter',13);
  await press('ArrowDown',40);
  await press('Enter',13);
  await tab(false,'app-canvas','Side');
  await modalKey('ArrowRight',39,'Side');
  await press('Enter',13);
  await tab(false,'app-canvas','Apply');
  await modalKey('Enter',13,'Applied 5 26 Final Right');
  await checkTree('adjusted', [['spinbutton','Quantity',{value:5}],['slider','Volume',{value:26}],
    ['combobox','Mode',{value:'Final'}],['button','Center',{disabled:true}]]);
  await tab(false,'app-canvas','Quantity');
  await tab(true,'app-canvas','Apply');
  await modalKey('Escape',27,'Email');
  await checkTree('restored', edited, [['dialog','Controls']]);
  await modalKey('F2',113,'Back');
  await checkTree('activate', [['button','Done']]);
  await evaluate(`document.querySelector('#app-canvas-semantics [aria-label="Done"]').click()`);
  await expectModalFocus('accessibility click','Email');
  await checkTree('dismissed', fields, [['dialog','Keyboard help']]);
  // Hit the visible Done button via the canvas, independent of the DOM action.
  await modalKey('F2',113,'Back');
  await call('Emulation.setTouchEmulationEnabled', {enabled:true}, sessionId);
  const touchPoint = await evaluate(`(() => {
    const rect = document.getElementById('app-canvas').getBoundingClientRect();
    return { x:rect.left + 110, y:rect.top + 194, id:7, force:0.75 };
  })()`);
  await call('Input.dispatchTouchEvent', {type:'touchStart', touchPoints:[touchPoint]}, sessionId);
  await expectModalFocus('touch down','Done');
  const second = {...touchPoint, id:12, x:touchPoint.x+30};
  await call('Input.dispatchTouchEvent', {type:'touchStart', touchPoints:[touchPoint, second]}, sessionId);
  await call('Input.dispatchTouchEvent', {type:'touchMove', touchPoints:[touchPoint, {...second, x:second.x+12}]}, sessionId);
  await expectModalFocus('two device ids on one surface','Pinch');
  await checkTree('two touches', [['dialog','Keyboard help'],['button','Done']]);
  await call('Input.dispatchTouchEvent', {type:'touchCancel', touchPoints:[]}, sessionId);
  await checkTree('touch cancelled', [['dialog','Keyboard help'],['button','Done']]);
  await call('Input.dispatchTouchEvent', {type:'touchStart', touchPoints:[touchPoint]}, sessionId);
  await call('Input.dispatchTouchEvent', {type:'touchEnd', touchPoints:[]}, sessionId);
  await expectModalFocus('touch tap','Email');
  await call('Emulation.setTouchEmulationEnabled', {enabled:false}, sessionId);
  await evaluate(`document.querySelector('#app-canvas-semantics [aria-label="Name"]').focus()`);
  await expectModalFocus('accessibility focus','Name');
  await tab(false,'app-canvas','Email');
  await tab(false,'after');
  const report = {browser:version.product, steps, composition, accessibility};
  if (assets) report.assets = await assets.check((method, params) => call(method, params, sessionId));
  console.log(JSON.stringify(report));
  await writeFile(join(directory,'browser-result.json'),JSON.stringify(report,null,2)+'\n');
} catch (error) {
  process.exitCode = 1;
  const result = {status:'failed',error:String(error)};
  await writeFile(join(directory,'browser-result.json'),JSON.stringify({result},null,2)+'\n');
  console.error(error);
} finally {
  socket?.close();
  await writeFile(join(directory,'chrome.stderr.log'),stderr);
  if (browser.exitCode === null) browser.kill('SIGTERM');
  await Promise.race([new Promise(resolve => browser.once('exit',resolve)),pause(2000)]);
  // Chrome ignores the first signal once a file was dropped through CDP.
  if (browser.exitCode === null && browser.signalCode === null) browser.kill('SIGKILL');
  server.close();
  await rm(profile,{recursive:true,force:true,maxRetries:3,retryDelay:100});
}
