'use strict';

function keeperForm(origin, ticket, credentials) {
    if (!window.isSecureContext || window !== window.top || location.origin !== origin ||
        location.protocol !== 'https:' || document.visibilityState !== 'visible') return 'none';
    const visible = field => !field.disabled && !field.readOnly && !field.matches(':disabled') &&
        !field.closest('[hidden],[inert],[aria-hidden=true]') &&
        field.checkVisibility({opacityProperty:true, visibilityProperty:true}) &&
        field.getBoundingClientRect().width > 8 && field.getBoundingClientRect().height > 8;
    const inputs = Array.from(document.querySelectorAll('input')).filter(visible);
    const passwords = inputs.filter(field => field.type === 'password');
    const hint = field => field.autocomplete.toLowerCase().split(/\s+/).at(-1);
    const password = passwords[0];
    if (passwords.length > 1 || (password && ['new-password', 'one-time-code'].includes(hint(password)))) return 'none';
    const candidates = inputs.filter(field =>
        ['email','text','tel'].includes(field.type) &&
        (!password || field.form === password.form) &&
        !['one-time-code','new-password'].includes(hint(field)) &&
        (field.type === 'email' || ['username','email'].includes(hint(field)) ||
            /^(user(name)?|email|login|user[_-]?id)$/i.test(field.name || field.id)));
    if (candidates.length > 1) return 'none';
    const username = candidates[0];
    if (!username && !password) return 'none';
    const form = (password || username).form;
    if (form && (new URL(form.action, location.href).origin !== origin ||
        Array.from(form.elements).some(button => button.hasAttribute('formaction') &&
            new URL(button.formAction, location.href).origin !== origin))) return 'none';
    const kind = password ? (username ? 'login' : 'password') : 'username';
    if (!credentials) {
        globalThis.hutrSelectedForm?.removeShortcut?.();
        globalThis.hutrSelectedForm = {ticket, username, password, kind, form};
        return kind;
    }
    const selected = globalThis.hutrSelectedForm;
    delete globalThis.hutrSelectedForm;
    if (!selected || selected.ticket !== ticket || selected.kind !== kind || selected.form !== form ||
        selected.username !== username || selected.password !== password) return 'none';
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    if (username) set.call(username, credentials[0]);
    if (password) set.call(password, credentials[1]);
    for (const field of [username, password].filter(Boolean)) {
        field.dispatchEvent(new Event('input', {bubbles:true}));
        field.dispatchEvent(new Event('change', {bubbles:true}));
    }
    return kind;
}

function keeperShortcut(ticket) {
    const selected = globalThis.hutrSelectedForm;
    if (!selected || selected.ticket !== ticket) return false;
    const field = selected.password || selected.username;
    const host = document.createElement('span');
    const shadow = host.attachShadow({mode:'closed'});
    const button = document.createElement('button');
    button.type = 'button';
    button.title = 'Выбрать запись KeePass в Hutr';
    button.setAttribute('aria-label', button.title);
    button.style.cssText = 'display:grid;place-items:center;width:30px;height:30px;padding:4px;border:1px solid #9777fb;border-radius:8px;background:#452c9c;color:white;cursor:pointer;box-shadow:0 2px 6px #0003';
    const icon = document.createElementNS('http://www.w3.org/2000/svg','svg');
    icon.setAttribute('viewBox','0 0 24 24');
    icon.setAttribute('width','19');
    const path = document.createElementNS(icon.namespaceURI,'path');
    path.setAttribute('d','M14 13a6 6 0 1 0-3-3L3 18v4h4v-3h3v-3z M17 6l1 1');
    path.setAttribute('fill','none');
    path.setAttribute('stroke','currentColor');
    path.setAttribute('stroke-width','2');
    icon.append(path);
    button.append(icon);
    shadow.append(button);
    const rect = field.getBoundingClientRect();
    if (rect.bottom < 0 || rect.top >= innerHeight || rect.right <= 0 || rect.left >= innerWidth) return false;
    const x = Math.min(innerWidth - 34, rect.right + 36 < innerWidth ? rect.right + 5 : rect.right - 34);
    const y = Math.max(0, Math.min(innerHeight - 32, rect.top + rect.height / 2 - 15));
    host.style.cssText = 'all:initial;position:fixed;z-index:2147483647;left:' + Math.max(x,0) + 'px;top:' + y + 'px';
    document.documentElement.append(host);
    return new Promise(resolve => {
        const dismiss = () => finish(false);
        const timer = setTimeout(dismiss,20000);
        function finish(ok) {
            host.remove();
            clearTimeout(timer);
            window.removeEventListener('scroll',dismiss,true);
            window.removeEventListener('resize',dismiss);
            document.removeEventListener('visibilitychange',dismiss);
            delete selected.removeShortcut;
            resolve(ok);
        }
        selected.removeShortcut = dismiss;
        window.addEventListener('scroll',dismiss,true);
        window.addEventListener('resize',dismiss);
        document.addEventListener('visibilitychange',dismiss);
        button.onclick = event => {
            if (event.isTrusted && field.isConnected && host.isConnected && selected === globalThis.hutrSelectedForm) finish(true);
        };
    });
}

async function keeperInspect() {
    const [tab] = await chrome.tabs.query({currentWindow:true, active:true});
    const site = new URL(tab.url);
    if (site.protocol !== 'https:' || site.username || site.password) throw Error();
    const id = crypto.randomUUID();
    const [frame] = await chrome.scripting.executeScript({
        target:{tabId:tab.id}, func:keeperForm, args:[site.origin, id, null]
    });
    if (!frame?.documentId || frame.frameId !== 0 || !frame.result) throw Error();
    return {id, origin:site.origin, tabId:tab.id, documentId:frame.documentId, fields:frame.result};
}

async function keeperPost(config, action, body) {
    const response = await fetch('http://' + config.host + '/' + action, {
        method:'POST', headers:{'Content-Type':'application/json', Authorization:config.auth},
        body:JSON.stringify(body), cache:'no-store', credentials:'omit', redirect:'error',
        signal:AbortSignal.timeout(4000)
    });
    if (!response.ok) throw Error(String(response.status));
    return response;
}

const keeperDecode = str => Uint8Array.from(atob(str), char => char.charCodeAt(0));

async function keeperConnect() {
    const config = await (await fetch(chrome.runtime.getURL('keeper.json'), {cache:'no-store'})).json();
    if (!/^127\.0\.0\.1:\d{1,5}$/.test(config.host)) throw Error();
    const bytes = keeperDecode(config.key);
    const auth = 'Bearer ' + btoa(String.fromCharCode(...new Uint8Array(await crypto.subtle.digest('SHA-256', bytes))));
    const key = await crypto.subtle.importKey('raw', bytes, 'AES-GCM', false, ['decrypt']);
    bytes.fill(0);
    return {host:config.host, auth, key};
}

async function keeperFinish(config, page) {
    const {id, origin, tabId, documentId, fields} = page;
    const end = Date.now() + 91000;
    while (Date.now() < end) {
        await new Promise(resolve => setTimeout(resolve, 600));
        const tab = await chrome.tabs.get(tabId);
        if (!tab.active || new URL(tab.url).origin !== origin) return false;
        const reply = await (await keeperPost(config, 'result', id)).json();
        if (reply.waiting) continue;
        const additionalData = new TextEncoder().encode(id + '|' + origin);
        const data = await crypto.subtle.decrypt({name:'AES-GCM', iv:keeperDecode(reply.iv), additionalData},
            config.key, keeperDecode(reply.data));
        const credentials = JSON.parse(new TextDecoder().decode(data));
        new Uint8Array(data).fill(0);
        const [frame] = await chrome.scripting.executeScript({
            target:{tabId, documentIds:[documentId]}, func:keeperForm, args:[origin, id, credentials]
        });
        credentials.fill('');
        if (frame?.result !== fields) throw Error();
        return true;
    }
    return false;
}

async function keeperAwaitApproval(config, page) {
    let filled = false;
    try {
        filled = await keeperFinish(config, page);
    } finally {
        if (!filled) await keeperPost(config, 'cancel', page.id).catch(() => {});
    }
}

chrome.runtime.onMessage.addListener((message, sender, respond) => {
    if (sender.id !== chrome.runtime.id || sender.tab || sender.url !== chrome.runtime.getURL('popup.html') ||
        message?.type !== 'keeper') return;
    (async () => {
        if (!chrome.scripting) return respond({error:'Откройте профиль вручную из Hutr. Для контейнера выберите «Окно Chromium».'});
        const page = await keeperInspect();
        const {id, origin, fields} = page;
        const shortcut = message.action === 'shortcut';
        const action = shortcut ? 'fill' : message.action;
        if (action === 'inspect') return respond({origin, fields, documentId:page.documentId});
        if (!['save','update','fill'].includes(action) || message.origin !== origin ||
            message.documentId !== page.documentId || message.fields !== fields ||
            (action === 'fill' && fields === 'none')) throw Error();
        if (shortcut) {
            const click = chrome.scripting.executeScript({
                target:{tabId:page.tabId, documentIds:[page.documentId]}, func:keeperShortcut, args:[id]
            });
            respond({shortcut:true});
            const [frame] = await click;
            if (!frame?.result || !(await chrome.tabs.get(page.tabId)).active) return;
        }
        const config = await keeperConnect();
        await keeperPost(config, 'prompt', {id, origin, fields, action});
        if (!shortcut) respond({accepted:true});
        if (action === 'fill') await keeperAwaitApproval(config, page).catch(() => {});
    })().catch(error => respond({error: error.message === '409' ? 'Завершите предыдущий запрос в Hutr.' :
        message.action === 'inspect' ? 'Откройте сайт с HTTPS и снова нажмите на расширение.' :
        'Проверьте вкладку и повторно откройте расширение. Убедитесь, что Hutr запущен.'}));
    return true;
});
