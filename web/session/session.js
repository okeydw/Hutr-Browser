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

async function initialize() {
    const response = await fetch(chrome.runtime.getURL('profile.json'), {cache:'no-store'});
    if (!response.ok) throw new Error();
    const {profile, provider, template, bookmarks} = await response.json();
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

mediaLink();
initialize().catch(() => showError('Не удалось прочитать параметры профиля.'));
