'use strict';

function showError(message) {
    const error = document.getElementById('error');
    error.textContent = message;
    error.hidden = false;
}

function mediaLink() {
    const link = document.querySelector('a[href="media.html"]');
    if (!link || !chrome.runtime.getContexts) return;
    const url = chrome.runtime.getURL('media.html');
    let opening = false;
    link.addEventListener('click', async event => {
        if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        if (opening) return;
        opening = true;
        link.setAttribute('aria-busy', 'true');
        try {
            const tabs = await chrome.runtime.getContexts({contextTypes: ['TAB'], documentUrls: [url]});
            if (typeof transferPreview === 'function' && await transferPreview(url, tabs)) return;
            const existing = tabs.find(tab => tab.frameId === 0 && tab.tabId >= 0);
            if (existing) {
                await chrome.tabs.update(existing.tabId, {active: true});
                await chrome.windows.update(existing.windowId, {focused: true});
            } else {
                await chrome.tabs.create({url});
            }
        } catch {
            showError('Не удалось открыть проигрыватель. Попробуйте ещё раз.');
        } finally {
            opening = false;
            link.removeAttribute('aria-busy');
        }
    });
}

function showProfileClock(clock) {
    const element = document.getElementById('profile-clock');
    if (!element || !clock) return;
    let formatter;
    try {
        formatter = new Intl.DateTimeFormat(clock.twelve ? 'en-US' : 'ru-RU', {
            timeZone: clock.zone || undefined, hour: '2-digit', minute: '2-digit',
            hourCycle: clock.twelve ? 'h12' : 'h23', timeZoneName: 'shortOffset'
        });
    } catch {
        return;
    }
    const label = clock.city || clock.zone || 'Системное время';
    element.title = formatter.resolvedOptions().timeZone;
    let timer;
    function tick() {
        clearTimeout(timer);
        const now = new Date();
        element.dateTime = now.toISOString();
        element.textContent = label + ' · ' + formatter.format(now);
        element.hidden = false;
        if (!document.hidden) timer = setTimeout(tick, 60000 - now.getTime() % 60000);
    }
    document.addEventListener('visibilitychange', tick);
    tick();
}

async function initialize() {
    const response = await fetch(chrome.runtime.getURL('profile.json'), {cache:'no-store'});
    if (!response.ok) throw new Error();
    const {profile, provider, template, bookmarks, clock} = await response.json();
    showProfileClock(clock);
    const links = document.getElementById('bookmarks');
    if (links && Array.isArray(bookmarks)) {
        for (const item of bookmarks) {
            try {
                const url = new URL(item.url);
                if (!['https:', 'http:'].includes(url.protocol) || url.username || url.password) continue;
                const anchor = document.createElement('a');
                anchor.textContent = item.title;
                anchor.title = url.href;
                anchor.href = url.href;
                anchor.rel = 'noreferrer';
                links.append(anchor);
            } catch {}
        }
    }
    document.getElementById('profile').textContent = profile;
    document.getElementById('provider').textContent = 'Поиск через ' + provider;
    document.title = profile + ' · Hutr';
    const form = document.getElementById('search');
    if (form) {
        form.addEventListener('submit', async event => {
            event.preventDefault();
            const query = form.elements.q.value.trim();
            if (!query) { form.elements.q.focus(); return; }
            if (template) {
                location.assign(template.replace('{searchTerms}', encodeURIComponent(query)));
            } else {
                try { await chrome.search.query({text:query, disposition:'CURRENT_TAB'}); }
                catch { showError('Не удалось открыть выбранный поисковик.'); }
            }
        });
        form.querySelector('button').disabled = false;
    }
    for (const button of document.querySelectorAll('[data-page]')) {
        button.addEventListener('click', async () => {
            try { await chrome.tabs.create({url:button.dataset.page === "start.html" ? chrome.runtime.getURL("start.html") : button.dataset.page}); window.close(); }
            catch { showError('Не удалось открыть страницу.'); }
        });
    }
}

async function groupAgentTabs() {
    const status = document.getElementById('agent-group-status');
    const title = document.getElementById('agent-group-title').value.trim() || 'Hutr MCP';
    try {
        if (!await chrome.permissions.request({permissions:['tabGroups']})) {
            status.textContent = 'Для группировки нужно разрешение Chromium.';
            return;
        }
        const selected = await chrome.tabs.query({highlighted:true, currentWindow:true});
        if (!selected.length || selected.some(t => t.pinned || t.groupId !== -1)) {
            status.textContent = 'Выделите незакреплённые вкладки вне групп.';
            return;
        }
        const groups = await chrome.tabGroups.query({windowId:selected[0].windowId, title});
        if (groups.length > 1) {
            status.textContent = 'Есть несколько групп с этим именем. Укажите другое.';
            return;
        }
        const tabIds = selected.map(t => t.id);
        const id = await chrome.tabs.group(groups.length ? {groupId:groups[0].id, tabIds} : {tabIds});
        if (!groups.length) await chrome.tabGroups.update(id, {title, color:'purple', collapsed:false});
        status.textContent = title + ' · Добавлено вкладок ' + tabIds.length;
    } catch {
        status.textContent = 'Не удалось создать группу. Проверьте выделение вкладок.';
    }
}

document.getElementById('agent-group')?.addEventListener('click', groupAgentTabs);
mediaLink();
initialize().catch(() => showError('Не удалось прочитать параметры профиля.'));
