// A companion page for test-browser-focus.mjs. Wait for the first presented
// frame before replying, so a synchronous initial render cannot hide lost wakes.
import {readFile, rm, writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as pause} from 'node:timers/promises';

export function assetFixture(directory) {
  const requested = [];
  const waiting = [];
  const responses = new Map([
    ['/pixel.png', ['image/png', Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==', 'base64')]],
    ['/square.svg', ['image/svg+xml',
      '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40" fill="blue"/></svg>']],
    ['/missing.png', null],
  ]);
  let released = false;
  async function serve(url, response, index) {
    if (url === '/assets') {
      response.setHeader('content-type', 'text/html');
      response.end(index('browser_assets', ['/NotoSans.ttf']));
    } else if (url === '/browser_assets.js' || url === '/browser_assets_bg.wasm') {
      response.setHeader('content-type', url.endsWith('.js') ? 'text/javascript' : 'application/wasm');
      response.end(await readFile(join(directory, url.slice(1))));
    } else if (url === '/NotoSans.ttf') {
      requested.push(url);
      response.end(await readFile(new URL('../examples/assets/NotoSans-Regular.ttf', import.meta.url)));
    } else if (responses.has(url)) {
      requested.push(url);
      const reply = () => {
        const data = responses.get(url);
        if (data) response.writeHead(200, {'Content-Type': data[0]}).end(data[1]);
        else response.writeHead(404).end();
      };
      if (released) reply();
      else waiting.push(reply);
    } else return false;
    return true;
  }

  async function check(call) {
    const evaluate = async expression => {
      const {result, exceptionDetails} = await call('Runtime.evaluate',
        {expression, returnByValue:true, awaitPromise:true});
      if (exceptionDetails) throw new Error(JSON.stringify(exceptionDetails));
      return result.value;
    };
    const origin = await evaluate('location.origin');
    await call('Page.navigate', {url: origin + '/assets'});
    for (let i = 0; i < 300; i++) {
      await pause(50);
      const ready = await evaluate(`location.pathname === '/assets' && globalThis.ready &&
        document.querySelector("#app-canvas-semantics")?.textContent.includes("Pending")`);
      if (ready && waiting.length === 3) break;
      if (i === 299) throw new Error('Pending requests: ' + JSON.stringify(requested));
    }
    released = true;
    for (const reply of waiting) reply();
    const drop = clip => checkDrop(call, evaluate, clip);
    const clip = await evaluate(`(() => {
      const {x,y} = document.querySelector("canvas").getBoundingClientRect();
      return {x,y,width:200,height:120,scale:1};
    })()`);
    let actual;
    for (let i = 0; i < 80; i++) {
      await pause(60);
      const {data} = await call('Page.captureScreenshot', {format:'png', clip});
      actual = await evaluate(`(async () => {
        const image = new Image();
        image.src = 'data:image/png;base64,${data}';
        await image.decode();
        const canvas = document.createElement('canvas');
        canvas.width = 200;
        canvas.height = 120;
        const c = canvas.getContext('2d');
        c.drawImage(image,0,0,200,120);
        const sample = y => [...c.getImageData(20,y,1,1).data];
        const ink = c.getImageData(0,80,180,40).data.some((v,i) => i%4 !== 3 && v < 160);
        return {png:sample(20),svg:sample(60),ink,
          text:document.querySelector('#app-canvas-semantics')?.textContent,
          failure:globalThis.failure || globalThis.lastError};
      })()`);
      if (actual.failure || requested.length !== 4) break;
      if (String(actual.png) === '255,0,0,255' && String(actual.svg) === '0,0,255,255' &&
          actual.ink && actual.text === 'Missing asset')
        return {requested, ...actual, dropped:await drop(clip)};
    }
    throw new Error(JSON.stringify({requested, actual}));
  }

  // Chrome sends the page what a real drag from the desktop would.
  async function checkDrop(call, evaluate, clip) {
    const path = join(directory, 'dropped file.txt');
    await writeFile(path, 'content');
    const send = (type, y, data = {items:[], files:[path]}) => call('Input.dispatchDragEvent',
      {type, x:clip.x+20, y:clip.y+y, data:{...data, dragOperationsMask:1}});
    const leaving = () => evaluate(
      `!dispatchEvent(new Event('beforeunload', {cancelable:true}))`);
    await evaluate(`globalThis.effects = [];
      for (const type of ['dragover','drop']) addEventListener(type, e =>
        effects.push([type, e.defaultPrevented, e.dataTransfer.dropEffect].join(' ')))`);
    const free = await leaving();
    let text;
    const shown = async part => {
      for (let i = 0; i < 80; i++) {
        await pause(50);
        text = await evaluate(`document.querySelector('#app-canvas-semantics')?.textContent`);
        if (text.includes(part)) return;
      }
      throw new Error(`No ${part} in ${text}`);
    };
    // The same from another page.
    const items = [['text/plain', 'plain ä'], ['text/html', '<b>rich</b>']];
    const words = {items:items.map(([mimeType, data]) => ({mimeType, data}))};
    for (const type of ['dragEnter', 'dragOver', 'dragOver', 'drop']) await send(type, 140, words);
    await shown('text: plain ä <b>rich</b>');
    await evaluate('effects.length = 0');
    await send('dragEnter', 20);
    await send('dragOver', 20);
    await send('dragOver', 140);
    await send('drop', 140);
    await shown('content');
    const result = {text, effects:await evaluate('effects'), asks:[free, await leaving()],
      failure:await evaluate('globalThis.failure || globalThis.lastError')};
    const seen = result.effects;
    if (!text.includes('dropped file.txt: content') || String(result.asks) !== 'false,true' ||
        seen[0] !== 'dragover true none' || !seen.includes('dragover true copy') ||
        !seen.at(-1).startsWith('drop true') || result.failure)
      throw new Error(JSON.stringify(result));
    result.dialogs = await checkDialogs(call, evaluate, clip);
    result.clipboard = await checkClipboard(call, evaluate, clip);
    // Really leave. Chrome asks first, and waits for the answer.
    await call('Page.enable');
    const left = call('Page.navigate', {url:'about:blank'});
    for (let i = 0; !result.dialog && i < 40; i++) {
      await pause(50);
      result.dialog = await call('Page.handleJavaScriptDialog', {accept:true}).then(() => true, () => false);
    }
    await left;
    if (!result.dialog) throw new Error('Chrome left without asking');
    return result;
  }
  // A click asks for a file, and the right button saves one.
  async function checkDialogs(call, evaluate, clip) {
    const press = async button => {
      for (const type of ['mousePressed', 'mouseReleased'])
        await call('Input.dispatchMouseEvent',
          {type, button, x:clip.x+20, y:clip.y+140, clickCount:1});
    };
    const until = async read => {
      for (let i = 0; i < 80; i++) {
        const value = await read();
        if (value) return value;
        await pause(50);
      }
    };
    const shows = text => until(() => evaluate(
      `document.querySelector('#app-canvas-semantics')?.textContent.includes(${JSON.stringify(text)})`));
    // Headless Chrome has no dialog, so stand in for it and keep the input.
    await evaluate(`HTMLInputElement.prototype.click = function () {
      globalThis.asked = this; globalThis.allowed = navigator.userActivation.isActive; }`);
    const asked = async () => {
      await evaluate('globalThis.asked = null');
      await press('left');
      return until(() => evaluate(
        `asked && [asked.type, asked.accept, asked.multiple, allowed].join(' ')`));
    };
    const result = {asked:await asked()};
    const path = join(directory, 'chosen.txt');
    await writeFile(path, 'picked');
    const {result:input} = await call('Runtime.evaluate', {expression:'asked'});
    await call('DOM.setFileInputFiles', {files:[path], objectId:input.objectId});
    result.chosen = await shows('chosen.txt: picked');
    await asked();
    await evaluate(`asked.dispatchEvent(new Event('cancel'))`);
    result.cancelled = await shows('nothing');

    const saved = join(directory, 'saved.txt');
    await rm(saved, {force:true});
    await call('Page.setDownloadBehavior', {behavior:'allow', downloadPath:directory});
    await press('right');
    result.saved = await until(() => readFile(saved, 'utf8').catch(() => ''));
    result.failure = await evaluate('globalThis.failure || globalThis.lastError');
    if (result.asked !== 'file .txt,.md false true' || !result.chosen || !result.cancelled ||
        result.saved !== 'from the app' || result.failure)
      throw new Error(JSON.stringify(result));
    return result;
  }
  // What a click and the DOM events exchange with the clipboard, which a stand
  // in replaces here. The real one belongs to the user.
  async function checkClipboard(call, evaluate, clip) {
    const press = async button => {
      for (const type of ['mousePressed', 'mouseReleased'])
        await call('Input.dispatchMouseEvent',
          {type, button, x:clip.x+20, y:clip.y+180, clickCount:1});
    };
    const until = async expression => {
      for (let i = 0; i < 80; i++) {
        const value = await evaluate(expression);
        if (value) return value;
        await pause(50);
      }
      throw new Error('never came true: ' + expression + ' ' +
        await evaluate('globalThis.failure || globalThis.lastError || document.querySelector("#app-canvas-semantics").textContent'));
    };
    await evaluate(`Object.defineProperty(navigator, 'clipboard', {value: {
      writeText: async text => { globalThis.written = {'text/plain': text}; },
      write: async items => {
        const forms = {allowed: navigator.userActivation.isActive};
        for (const type of items[0].types) {
          const blob = await items[0].getType(type);
          forms[type] = type === 'image/png' ? (await createImageBitmap(blob)).width : await blob.text();
        }
        globalThis.written = forms;
      }}})`);
    await press('left');
    const result = {click:await until('globalThis.written'), title:await evaluate('document.title')};
    result.event = await evaluate(`(() => {
      const clipboardData = new DataTransfer();
      const event = new ClipboardEvent('copy', {clipboardData, cancelable:true});
      document.querySelector('canvas').dispatchEvent(event);
      return [clipboardData.getData('text/plain'), clipboardData.getData('text/html'), event.defaultPrevented].join(' ');
    })()`);
    const paste = async (fill, expected) => {
      await evaluate(`(async () => {
        const clipboardData = new DataTransfer();
        const canvas = new OffscreenCanvas(3, 2);
        canvas.getContext('2d').fillRect(0, 0, 3, 2);
        const png = await canvas.convertToBlob();
        ${fill}
        document.querySelector('canvas').dispatchEvent(new ClipboardEvent('paste', {clipboardData, cancelable:true}));
      })()`);
      await until(`document.querySelector('#app-canvas-semantics')?.textContent.includes(${JSON.stringify(expected)})`);
    };
    const picture = "clipboardData.items.add(new File([png], 'image.png', {type:'image/png'}));";
    await paste(`clipboardData.setData('text/plain', 'a'); clipboardData.setData('text/html', '<p>a</p>'); ${picture}`,
      '(Some("a"), Some("<p>a</p>"), None, None)');
    await paste(picture, '(None, None, Some((3, 2)), None)');
    await paste("clipboardData.items.add(new File(['x'], 'x.txt'));", '(None, None, None, Some(1))');
    await press('right');
    result.fullscreen = await until('document.fullscreenElement?.id');
    await evaluate('document.exitFullscreen()');
    result.failure = await evaluate('globalThis.failure || globalThis.lastError');
    const {click} = result;
    if (click['text/plain'] !== 'plain' || click['text/html'] !== '<b>rich</b>' || click['image/png'] !== 1 ||
        !click.allowed || result.title !== 'Copied' || result.event !== 'event text <i>event</i> true' ||
        result.fullscreen !== 'app-canvas' || result.failure)
      throw new Error(JSON.stringify(result));
    return result;
  }
  return {serve, check};
}
