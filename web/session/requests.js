'use strict';

const byId = id => document.getElementById(id);
const raw = byId('raw');
const result = byId('result');
const send = byId('send');
const limit = 1024 * 1024;
let entries = [];
let selection;
let original = '';
let active;

function status(text, tone = '') {
  byId('status').textContent = text;
  byId('status').dataset.tone = tone;
}

function readRequest(text) {
  const split = text.indexOf('\n\n');
  const body = split < 0 ? '' : text.slice(split + 2);
  const lines = (split < 0 ? text : text.slice(0, split)).trimEnd().split('\n');
  const first = lines.shift().trim().match(/^([a-z]+)\s+(\S+)(?:\s+HTTP\/1\.1)?$/i);
  if (!first) throw new Error('В первой строке укажите метод и полный URL, например GET https://example.org/');
  const method = first[1].toUpperCase();
  if (!['GET','HEAD','POST','PUT','PATCH','DELETE','OPTIONS'].includes(method)) throw new Error('Метод не поддерживается.');
  if (/\{\{[A-Za-z_]\w*\}\}/.test(text)) throw new Error('В запросе остались переменные {{…}}. Укажите значения вручную.');
  let url;
  try { url = new URL(first[2]); } catch { throw new Error('Проверьте полный URL в первой строке.'); }
  if (!['https:','http:'].includes(url.protocol) || url.username || url.password || url.hash) {
    throw new Error('Нужен адрес HTTP или HTTPS без логина, пароля и фрагмента.');
  }
  if (lines.length > 64) throw new Error('Допустимо до 64 заголовков.');
  const headers = new Headers();
  for (const [index, line] of lines.entries()) {
    const colon = line.indexOf(':');
    if (colon < 1) throw new Error('Строка ' + (index + 2) + '. Нужен заголовок или пустая строка перед телом.');
    const key = line.slice(0, colon).trim();
    if (/^(proxy-|sec-|(?:cookie2?|host|origin|content-length|referer|connection|upgrade|te|transfer-encoding|trailer|expect|user-agent|accept-encoding|access-control-request-headers|access-control-request-method|keep-alive|via|date|dnt)$)/i.test(key)) {
      throw new Error('Заголовком ' + key + ' управляет Chromium. Уберите его из запроса.');
    }
    try { headers.append(key, line.slice(colon + 1).trim()); }
    catch { throw new Error('Проверьте заголовок в строке ' + (index + 2) + '.'); }
  }
  if (body && ['GET','HEAD'].includes(method)) throw new Error(method + ' не принимает тело запроса.');
  if (new TextEncoder().encode(body).length > limit) throw new Error('Тело запроса больше 1 МиБ.');
  return new Request(url, {method, headers, body:body || undefined, credentials:'omit', cache:'no-store',
    redirect:'error', referrerPolicy:'no-referrer', mode:'cors'});
}

async function bodyText(response) {
  if (!response.body) return '';
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let output = '';
  let remaining = limit;
  while (true) {
    const {value, done} = await reader.read();
    if (done) return output + decoder.decode();
    if (value.length > remaining) {
      await reader.cancel();
      return output + decoder.decode(value.subarray(0, remaining)) + '\n\n[Показан первый 1 МиБ]';
    }
    output += decoder.decode(value, {stream:true});
    remaining -= value.length;
  }
}

async function submit() {
  if (active) {
    active.abort();
    return;
  }
  let request;
  try { request = readRequest(raw.value); }
  catch (error) { status('Проверьте запрос', 'error'); result.textContent = error.message; raw.focus(); return; }
  const controller = new AbortController();
  active = controller;
  const timer = setTimeout(() => controller.abort('timeout'), 20000);
  const start = performance.now();
  send.textContent = 'Отменить';
  raw.readOnly = true;
  byId('new').disabled = true;
  byId('list').inert = true;
  result.textContent = '';
  status('Ждём ответ…');
  try {
    const response = await fetch(request, {signal:controller.signal});
    const text = await bodyText(response);
    const headers = Array.from(response.headers, ([key,value]) => key + ': ' + value);
    result.textContent = [response.status + ' ' + response.statusText, ...headers, '', text].join('\n');
    status('HTTP ' + response.status + ' · ' + Math.round(performance.now() - start) + ' мс', response.ok ? 'ok' : 'error');
  } catch {
    const aborted = controller.signal.aborted;
    status(aborted ? (controller.signal.reason === 'timeout' ? 'Время истекло' : 'Отменено') : 'Нет ответа', 'error');
    result.textContent = aborted ? 'Запрос остановлен.' : 'Не удалось прочитать ответ. Проверьте адрес, подключение, CORS и перенаправления. Сервер мог получить запрос.';
  } finally {
    clearTimeout(timer);
    raw.readOnly = false;
    active = null;
    send.textContent = 'Отправить';
    byId('new').disabled = false;
    byId('list').inert = false;
  }
}

function openEntry(entry) {
  if (active || (raw.value !== original && !confirm('Заменить текущий текст запроса?'))) return;
  selection = entry;
  original = entry ? [entry.method + ' ' + entry.url + ' HTTP/1.1', ...entry.headers.map(([k,v]) => k + ': ' + v), '', entry.body ?? ''].join('\n') : '';
  raw.value = original;
  original = raw.value;
  byId('title').textContent = entry?.name ?? 'Новый запрос';
  byId('title').title = byId('title').textContent;
  result.textContent = 'Здесь появятся доступные заголовки и тело ответа.';
  status('Нет ответа');
  render();
  raw.focus();
}

function render() {
  const list = byId('list');
  list.replaceChildren();
  const filter = byId('filter').value.toLowerCase().trim();
  let category;
  for (const item of entries) {
    if (![item.name,item.collection,item.method].some(v => v.toLowerCase().includes(filter))) continue;
    if (item.collection !== category) {
      category = item.collection;
      const title = document.createElement('strong');
      title.textContent = category;
      list.append(title);
    }
    const button = document.createElement('button');
    const verb = document.createElement('b');
    const name = document.createElement('span');
    verb.textContent = item.method;
    name.textContent = item.name;
    button.title = item.name;
    button.append(verb, name);
    button.setAttribute('aria-current', String(item === selection));
    button.onclick = () => openEntry(item);
    list.append(button);
  }
  if (entries.length && !list.childElementCount) list.textContent = 'Запросы не найдены';
  byId('guide').hidden = entries.length > 0;
}

send.onclick = submit;
byId('new').onclick = () => openEntry();
byId('filter').oninput = render;
raw.onkeydown = event => {
  if ((event.ctrlKey || event.metaKey) && event.key === 'Enter' && !active && !event.repeat) {
    event.preventDefault();
    submit();
  }
};
Promise.all(['profile.json','requests.json'].map(name => fetch(chrome.runtime.getURL(name), {cache:'no-store'}).then(r => r.json())))
  .then(([profile, requests]) => {
    byId('profile').textContent = profile.profile;
    entries = requests.sort((a,b) => a.collection.localeCompare(b.collection) || a.name.localeCompare(b.name));
    render();
  }).catch(() => { byId('guide').textContent = 'Коллекции недоступны. Перезапустите профиль.'; });
