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
  const state = () => evaluate(`({ready:!!globalThis.ready, target:document.activeElement?.id || document.activeElement?.localName,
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
  // While the app edits text, an element that can be edited has the focus.
  const inApp = title => ['Name', 'Email', 'Quantity'].includes(title) ? 'textarea' : 'app-canvas';
  async function tab(reverse, target, title) {
    if (target === 'app-canvas') target = inApp(title);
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
  // Chrome composes as with a system IME, which is not itself involved.
  await tab(false, 'app-canvas');
  await tab(false, 'app-canvas', 'Name');
  const insert = text => call('Input.insertText', {text}, sessionId);
  const compose = text => call('Input.imeSetComposition',
    {text, selectionStart:text.length, selectionEnd:text.length}, sessionId);
  const composition = [];
  async function checkComposition(steps, expected, target = 'textarea') {
    await evaluate("document.title = 'No field event'");
    await steps();
    const actual = await state();
    composition.push(actual);
    if (actual.failure || actual.target !== target || actual.title !== expected) {
      throw new Error(JSON.stringify({steps:String(steps), expected, composition}));
    }
  }
  await checkComposition(async () => { await compose('ㄧㄣ'); await compose(''); }, 'No field event');
  await checkComposition(async () => { await compose('ㄧㄣ'); await compose('音'); }, 'No field event');
  // The browser confirms the text when the page goes elsewhere, once.
  await checkComposition(() => evaluate("document.getElementById('before').focus()"), 'Name length 1', 'before');
  await checkComposition(() => evaluate("document.getElementById('app-canvas').focus()"), 'No field event');
  await tab(false, 'app-canvas', 'Email');
  const [preedit, word, lastPreedit, last] = process.argv.includes('--zh-only')
    ? ['ㄓㄨˋ', '注音', 'ㄗ', '字']
    : ['にほん', '日本', 'ご', '語'];
  await checkComposition(async () => { await compose(preedit); await compose(word); }, 'No field event');
  await checkComposition(() => insert(word), 'Email length 2');
  await checkComposition(async () => { await compose(lastPreedit); await compose(''); }, 'No field event');
  await checkComposition(async () => { await compose(lastPreedit); await insert(last); }, 'Email length 3');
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
  async function expectModalFocus(key, expected, target = inApp(expected)) {
    for (let attempt = 0; attempt < 100; ++attempt) {
      const actual = await state();
      if (actual.failure) throw new Error(JSON.stringify(actual));
      if (actual.title === expected && actual.target === target) {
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

  // A phone shows its keyboard only while an element that can be edited has
  // the focus. Headless Chrome has no keyboard to look at.
  async function checkOnScreenKeyboard() {
    const {left, top} = await evaluate(`(() => {
      const {left, top} = document.getElementById('app-canvas').getBoundingClientRect();
      globalThis.blurs = 0;
      document.querySelector('textarea').addEventListener('blur', () => ++globalThis.blurs);
      return {left, top};
    })()`);
    const name = {x:left + 60, y:top + 110}, email = {x:left + 60, y:top + 170}, margin = {x:left + 330, y:top + 270};
    const touch = (type, ...touchPoints) => call('Input.dispatchTouchEvent', {type, touchPoints}, sessionId);
    const tap = async point => { await touch('touchStart', point); await touch('touchEnd'); };
    const clear = () => evaluate("document.title = 'No field event'");
    const expectText = async (stage, field, value) => {
      await expectModalFocus(stage, `${field} length ${[...value].length}`, 'textarea');
      await checkTree(stage, [['textbox', field, {value}]]);
      await clear();
    };
    const key = async (key, params) => {
      await call('Input.dispatchKeyEvent', {type:'keyDown', key, ...params}, sessionId);
      await call('Input.dispatchKeyEvent', {type:'keyUp', key, ...params, text:undefined, commands:undefined}, sessionId);
    };
    await clear();
    await tap(margin);
    for (let attempt = 0; (await state()).target !== 'app-canvas'; ++attempt) {
      if (attempt === 50) throw new Error('The keyboard stays without an editor');
      await pause(20);
    }
    // A swipe that starts on a field scrolls.
    await touch('touchStart', name);
    await touch('touchMove', {...name, y:name.y - 40});
    await touch('touchEnd');
    await expectModalFocus('swipe', 'Name', 'app-canvas');
    await tap(name);
    await expectModalFocus('tap', 'Name');
    await clear();
    await key('a', {code:'KeyA', windowsVirtualKeyCode:65, text:'a'});
    await expectText('key with text', 'Name', '音a');
    await insert('bc');
    await expectText('text without a key', 'Name', '音abc');
    await compose('ㄓㄨ');
    await compose('ㄓㄨˋ');
    await insert('注');
    await expectText('composition', 'Name', '音abc注');
    await compose('hel');
    await compose('');
    await insert('!');
    await expectText('canceled composition', 'Name', '音abc注!');
    await key('Backspace', {code:'Backspace', windowsVirtualKeyCode:8});
    await expectText('Backspace', 'Name', '音abc注');
    await key('Unidentified', {windowsVirtualKeyCode:229, commands:['DeleteBackward']});
    await expectText('deletion without a key', 'Name', '音abc');
    await evaluate('globalThis.blurs = 0');
    await tap(name);
    await tap(email);
    await expectModalFocus('next field', 'Email');
    if (await evaluate('globalThis.blurs')) throw new Error('A tap in an editor closes the keyboard');
    await clear();
    // Text that is still being composed stays in the field it began in.
    await compose('ㄗ');
    await tap(name);
    await expectModalFocus('leave a composition', 'Name');
    await clear();
    await insert('d');
    await expectText('text after leaving', 'Name', '音abcd');
    // The user hides the keyboard, and gets it back with another tap.
    await evaluate("document.activeElement.blur()");
    await tap(name);
    if ((await state()).target !== 'textarea') throw new Error('The keyboard does not come back');
    for (const reverse of [true, false]) {
      await tap(reverse ? name : email);
      await tab(reverse, reverse ? 'before' : 'after');
    }
  }

  // What a mouse and a real keyboard do in an editor.
  async function checkEditing() {
    await tab(true, 'app-canvas');
    await tab(true, 'app-canvas', 'Email');
    await tab(true, 'app-canvas', 'Name');
    const primary = process.platform === 'darwin' ? 4 : 2;
    const key = async (key, params) => {
      await call('Input.dispatchKeyEvent', {type:params.text ? 'keyDown' : 'rawKeyDown', key, ...params}, sessionId);
      await call('Input.dispatchKeyEvent', {type:'keyUp', key, ...params, text:undefined, commands:undefined}, sessionId);
    };
    const letter = (name, params) => key(name, {code:`Key${name.toUpperCase()}`,
      windowsVirtualKeyCode:name.toUpperCase().charCodeAt(0), ...params});
    const expectName = value => checkTree(value, [['textbox','Name',{value}]]);
    await letter('a', {modifiers:primary});
    await letter('e', {text:'e'});
    await expectName('e');
    // Holding a key on macOS offers accents, and the choice replaces the letter.
    await evaluate("document.activeElement.setSelectionRange(1, 2)");
    await insert('é');
    await expectName('é');
    // The events of the clipboard arrive. They stop here, before anything
    // touches the clipboard of the system. No other key gets to the browser.
    await evaluate(`(() => {
      globalThis.seen = [];
      for (const kind of ['copy', 'cut', 'paste']) window.addEventListener(kind, event => {
        seen.push(kind + ' ' + event.target.localName);
        event.stopImmediatePropagation();
      }, true);
      window.addEventListener('keydown', event => {
        if (event.key === 's') seen.push('save ' + event.defaultPrevented);
      });
    })()`);
    await letter('c', {modifiers:primary, commands:['copy']});
    await letter('x', {modifiers:primary, commands:['cut']});
    await letter('v', {modifiers:primary, commands:['paste']});
    await letter('s', {modifiers:primary});
    const seen = await evaluate("seen.join()");
    if (seen !== 'copy textarea,cut textarea,paste textarea,save true') throw new Error(seen);
    await expectName('é');
    // A click ends a composition where it is, and the editor stays active.
    const point = await evaluate(`(() => {
      const {left, top} = document.getElementById('app-canvas').getBoundingClientRect();
      return {x:left + 21, y:top + 110};
    })()`);
    await compose('ㄧㄣ');
    await compose('音');
    for (const type of ['mousePressed', 'mouseReleased']) {
      await call('Input.dispatchMouseEvent', {type, ...point, button:'left', clickCount:1}, sessionId);
    }
    await expectName('é音');
    await insert('a');
    await expectName('aé音');
    // A screen reader follows the editor, not the invisible field.
    const label = await evaluate(`document.getElementById(
      document.activeElement.getAttribute('aria-activedescendant')).getAttribute('aria-label')`);
    if (label !== 'Name' || (await state()).target !== 'textarea') throw new Error(`Reads ${label}`);
  }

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
  await checkOnScreenKeyboard();
  await call('Emulation.setTouchEmulationEnabled', {enabled:false}, sessionId);
  await evaluate(`document.querySelector('#app-canvas-semantics [aria-label="Name"]').focus()`);
  await expectModalFocus('accessibility focus','Name');
  await tab(false,'app-canvas','Email');
  await tab(false,'after');
  await checkEditing();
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
