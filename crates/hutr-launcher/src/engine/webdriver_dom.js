const elementKey = 'element-6066-11e4-a52e-4f735466cecf';
const shadowKey = 'shadow-6066-11e4-a52e-4f735466cecf';
const cacheKey = Symbol.for('hutr.webdriver.dom.references');

function uuid() {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 15) | 64;
  bytes[8] = (bytes[8] & 63) | 128;
  const hex = Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
  return [hex.slice(0, 8), hex.slice(8, 12), hex.slice(12, 16), hex.slice(16, 20), hex.slice(20)].join('-');
}

if (globalThis[cacheKey]?.document !== document) {
  const live = new Map();
  globalThis[cacheKey] = {
    document, id: uuid(), live, issued: new Set(), references: new WeakMap(),
    collected: new FinalizationRegistry(live.delete.bind(live)),
  };
}
const cache = globalThis[cacheKey];
const context = args.context ?? '';

function fail(error, message) {
  throw { error, message };
}

function requireLive(node, shadow) {
  if (!node || !node.isConnected || node.ownerDocument !== document) {
    fail(shadow ? 'detached shadow root' : 'stale element reference', 'Узел больше не принадлежит открытому документу');
  }
}

function reference(node) {
  const shadow = node instanceof ShadowRoot;
  if (!shadow && !(node instanceof Element)) fail('invalid argument', 'Ожидается элемент или ShadowRoot');
  requireLive(node, shadow);
  let token = cache.references.get(node);
  if (!token) {
    token = uuid();
    const key = (shadow ? 's' : 'e') + token;
    cache.live.set(key, new WeakRef(node));
    cache.issued.add(key);
    cache.collected.register(node, key);
    cache.references.set(node, token);
  }
  const id = [context, cache.id, shadow ? 's' : 'e', token].join(':');
  return { [shadow ? shadowKey : elementKey]: id };
}

function resolve(value, shadow = false) {
  const id = typeof value === 'string' ? value : value?.[shadow ? shadowKey : elementKey];
  const missing = shadow ? 'no such shadow root' : 'no such element';
  if (typeof id !== 'string') fail('invalid argument', 'Ожидается идентификатор узла');
  const parts = id.split(':');
  const uuidPattern = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
  if (parts.length !== 4 || parts[0] !== context || parts[2] !== (shadow ? 's' : 'e') ||
      !uuidPattern.test(parts[1]) || !uuidPattern.test(parts[3])) {
    fail(missing, 'Неизвестный узел в текущем контексте');
  }
  if (parts[1] !== cache.id) {
    fail(shadow ? 'detached shadow root' : 'stale element reference', 'Документ узла сменился');
  }
  const key = parts[2] + parts[3];
  if (!cache.issued.has(key)) fail(missing, 'Неизвестный идентификатор узла');
  const node = cache.live.get(key)?.deref();
  requireLive(node, shadow);
  return node;
}

function find() {
  const root = args.element != null ? resolve(args.element) :
    args.shadow != null ? resolve(args.shadow, true) : document;
  const selector = args.value;
  if (typeof selector !== 'string') fail('invalid argument', 'Ожидается строка локатора');
  let nodes;
  try {
    switch (args.using) {
      case 'css selector':
        nodes = root.querySelectorAll(selector);
        break;
      case 'tag name':
        nodes = root.getElementsByTagName ? root.getElementsByTagName(selector) :
          Array.from(root.querySelectorAll('*')).filter(node => selector === '*' || node.tagName.toLowerCase() === selector);
        break;
      case 'xpath': {
        const result = document.evaluate(selector, root, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
        nodes = Array.from({length: result.snapshotLength}, (_, index) => result.snapshotItem(index));
        if (nodes.some(node => !(node instanceof Element))) fail('invalid selector', 'XPath вернул узел другого типа');
        break;
      }
      case 'link text':
      case 'partial link text':
        nodes = Array.from(root.querySelectorAll('a')).filter(link => {
          const text = renderedText(link);
          return args.using === 'link text' ? text === selector : text.includes(selector);
        });
        break;
      default:
        fail('invalid argument', 'Неизвестный тип локатора');
    }
  } catch (error) {
    if (error instanceof DOMException) fail('invalid selector', error.message);
    throw error;
  }
  if (args.many) return Array.from(nodes, reference);
  if (!nodes.length) fail('no such element', 'Элемент не найден');
  return reference(nodes[0]);
}

function frame() {
  if (args.id === null) return null;
  if (typeof args.id === 'number') {
    if (!Number.isInteger(args.id) || args.id < 0 || args.id > 65535) fail('invalid argument', 'Некорректный индекс фрейма');
    if (args.id < window.frames.length) {
      const target = window.frames[args.id];
      const roots = [document];
      while (roots.length) {
        for (const node of roots.pop().querySelectorAll('*')) {
          if ((node instanceof HTMLIFrameElement || node instanceof HTMLFrameElement) &&
              node.contentWindow === target) return reference(node);
          if (node.shadowRoot) roots.push(node.shadowRoot);
        }
      }
    }
  } else {
    if (typeof args.id?.[elementKey] !== 'string') fail('invalid argument', 'Ожидается ссылка на элемент фрейма');
    const node = resolve(args.id);
    if (node instanceof HTMLIFrameElement || node instanceof HTMLFrameElement) {
      for (let index = 0; index < window.frames.length; index++) {
        if (window.frames[index] === node.contentWindow) return reference(node);
      }
    }
  }
  fail('no such frame', 'В активном документе нет такого дочернего фрейма');
}

try {
  if (command === 'find') return { value: find() };
  if (command === 'active') {
    if (!document.activeElement) fail('no such element', 'В текущем документе нет активного элемента');
    return { value: reference(document.activeElement) };
  }
  if (command === 'frame') return { value: frame() };
  if (command === 'actionPoint') return { value: actionPoint(args.element == null ? null : resolve(args.element), args) };
  if (command === 'serialize') return { value: reference(args.node) };
  if (command === 'resolve' && args.shadow != null) return { value: resolve(args.shadow, true) };
  const node = resolve(args.element);
  switch (command) {
    case 'resolve': return { value: node };
    case 'text': return { value: renderedText(node) };
    case 'name': return { value: node.localName };
    case 'screenshot': return { clip: screenshotClip(node) };
    case 'rect': {
      const {x, y, width, height} = node.getBoundingClientRect();
      return { value: {x: x + window.scrollX, y: y + window.scrollY, width, height} };
    }
    case 'css': return { value: getComputedStyle(node).getPropertyValue(args.name) };
    case 'selected':
      return { value: node instanceof HTMLOptionElement ? node.selected :
        node instanceof HTMLInputElement && ['checkbox', 'radio'].includes(node.type) && node.checked };
    case 'enabled': {
      const optionParent = node instanceof HTMLOptionElement || node instanceof HTMLOptGroupElement;
      const disabled = node.matches(':disabled') || (optionParent && node.closest('select:disabled,optgroup:disabled'));
      return { value: document.contentType === 'text/html' && !disabled };
    }
    case 'attribute': {
      const booleans = /^(?:allowfullscreen|allowpaymentrequest|async|autofocus|autoplay|checked|compact|complete|controls|declare|default|defaultchecked|defaultmuted|defaultselected|defer|disabled|ended|formnovalidate|hidden|indeterminate|inert|ismap|itemscope|loop|multiple|muted|nohref|nomodule|noresize|noshade|novalidate|nowrap|open|paused|playsinline|pubdate|readonly|required|reversed|scoped|seamless|seeking|selected|truespeed|typemustmatch)$/i;
      const value = node.getAttribute(args.name);
      return { value: value !== null && node instanceof HTMLElement && booleans.test(args.name) ? 'true' : value };
    }
    case 'shadow':
      if (!node.shadowRoot) fail('no such shadow root', 'У элемента нет открытого ShadowRoot');
      return { value: reference(node.shadowRoot) };
    case 'actions': return await webdriverAction(node, args);
    default: fail('unknown command', 'Неизвестная команда DOM');
  }
} catch (error) {
  return { error: error.error ?? 'javascript error', message: String(error.message ?? error) };
}
