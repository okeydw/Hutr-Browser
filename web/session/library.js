'use strict';

const mediaLibrary = (() => {
    const root = document.getElementById('media-library');
    const popup = document.body.classList.contains('popup');
    const channel = new BroadcastChannel('hutr-library');
    const read = id => transaction('data', 'readonly', tx => tx.objectStore('data').get(id));
    if (!root) return {read, channel};
    const node = (tag, cls, text = '') => {
        const el = document.createElement(tag);
        el.className = cls;
        el.textContent = text;
        return el;
    };
    const list = node('div', 'library-list');
    const count = document.getElementById('library-count') || node('span', 'library-count');
    const message = document.getElementById('library-message') || node('p', 'library-message');
    const stage = node('div', 'library-stage');
    const media = node('div', 'library-media');
    const empty = node('p', 'library-empty', 'Здесь появятся добавленные видео и аудиофайлы.');
    let selectTrack, removeTrack, preview, current, generation = 0, refresh = 0;
    function report(text, error = false) {
        message.textContent = text;
        message.classList.toggle('library-error', error);
    }

    function transaction(stores, mode, action) {
        return new Promise((resolve, reject) => {
            const request = indexedDB.open('hutr-media', 1);
            request.onupgradeneeded = () => {
                request.result.createObjectStore('tracks', {keyPath:'id'});
                request.result.createObjectStore('data');
            };
            request.onerror = () => reject(request.error);
            request.onsuccess = () => {
                const db = request.result;
                let tx;
                try {
                    tx = db.transaction(stores, mode);
                    const result = action(tx);
                    tx.oncomplete = () => resolve(result?.result);
                    tx.onabort = () => reject(tx.error);
                } catch (e) {
                    tx?.abort();
                    reject(e);
                } finally {
                    db.close();
                }
            };
        });
    }

    async function store(file, kind, duration, id) {
        const track = {id, kind, duration, name:file.name, size:file.size, modified:file.lastModified, saved:Date.now()};
        await transaction(['tracks','data'], 'readwrite', tx => {
            tx.objectStore('tracks').put(track);
            tx.objectStore('data').put(file.slice(0, file.size, file.type), id);
        });
    }

    const identify = (file, kind) => JSON.stringify([kind, file.name, file.size, file.lastModified]);
    function save(file, kind, duration) {
        const id = identify(file, kind);
        report('Сохраняем в медиатеку…');
        store(file, kind, duration, id).then(() => {
            report('');
            channel.postMessage({updated:true});
            render();
        }, e => report(storageError(e), true));
        return id;
    }

    function storageError(error) {
        return error?.name === 'QuotaExceededError'
            ? 'Недостаточно места в профиле. Удалите ненужные файлы и повторите.'
            : 'Не удалось сохранить копию. Проверьте доступ к файлу и свободное место.';
    }

    function stopPreview() {
        if (!preview) return;
        preview.onerror = null;
        preview.pause();
        URL.revokeObjectURL(preview.src);
        preview.removeAttribute('src');
        preview.load();
        preview = current = null;
        media.replaceChildren();
        stage.classList.remove('has-preview');
        list.querySelector('[aria-current]')?.removeAttribute('aria-current');
    }

    async function open(track, row) {
        const token = ++generation;
        report('');
        try {
            const data = await read(track.id);
            if (token !== generation) return;
            if (!data) {
                render();
                return report('Файл уже удалён из медиатеки.');
            }
            const file = new File([data], track.name, {type:data.type, lastModified:track.modified});
            if (popup) {
                selectTrack(track.kind, file, track.id);
                root.closest('details').open = false;
                return;
            }
            stopPreview();
            current = track.id;
            row.setAttribute('aria-current','true');
            stage.classList.add('has-preview');
            const player = preview = document.createElement(track.kind);
            player.playsInline = player.controls = true;
            player.volume = 0.7;
            player.onerror = () => {
                stopPreview();
                report('Файл не воспроизводится. Проверьте кодек.', true);
            };
            player.src = URL.createObjectURL(file);
            media.replaceChildren(player, node('bdi', 'library-title', file.name));
            try {
                await player.play();
            } catch (e) {
                if (preview === player && e.name !== 'AbortError') {
                    report(e.name === 'NotAllowedError' ? 'Нажмите воспроизведение в плеере.' : 'Ошибка воспроизведения.', true);
                }
            }
        } catch {
            report('Не удалось прочитать файл из медиатеки.', true);
        }
    }

    function removed(id) {
        generation++;
        if (id === current) stopPreview();
        removeTrack?.(id);
    }

    async function erase(id) {
        try {
            await transaction(['tracks','data'], 'readwrite', tx => {
                tx.objectStore('tracks').delete(id);
                tx.objectStore('data').delete(id);
            });
            removed(id);
            channel.postMessage({removed:id});
            render();
            report('Копия удалена. Исходный файл сохранён.');
        } catch {
            report('Не удалось удалить копию из профиля.', true);
        }
    }

    function describe(track) {
        const seconds = Math.floor(track.duration);
        const size = track.size < 1048576 ? Math.ceil(track.size / 1024) + ' КБ' :
            (track.size / 1048576).toLocaleString('ru', {maximumFractionDigits:1}) + ' МБ';
        return [track.kind === 'video' ? 'Видео' : 'Звук', Number.isFinite(seconds) &&
            Math.floor(seconds/60) + ':' + String(seconds%60).padStart(2,'0'), size].filter(Boolean).join(' · ');
    }

    function iconButton(cls, title, path) {
        const button = node('button', cls);
        button.type = 'button';
        button.title = title;
        button.setAttribute('aria-label', title);
        const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
        svg.setAttribute('viewBox','0 0 24 24');
        svg.setAttribute('aria-hidden','true');
        const shape = document.createElementNS(svg.namespaceURI, 'path');
        shape.setAttribute('d', path);
        svg.append(shape);
        button.append(svg);
        return button;
    }

    function rowFor(track) {
        const row = node('div','library-track');
        if (track.id === current) row.setAttribute('aria-current','true');
        const play = iconButton('library-play', 'Воспроизвести ' + track.name, 'M7 4v16l13-8Z');
        const del = iconButton('library-delete', 'Удалить из медиатеки ' + track.name,
            'M3 6h18M9 6V3h6v3m-10 0 1 15h12l1-15M10 10v7m4-7v7');
        const info = node('div','library-info');
        info.title = track.name;
        info.append(node('bdi','library-title',track.name), node('span','library-meta',describe(track)));
        info.onclick = play.onclick = () => open(track, row);
        del.onclick = () => erase(track.id);
        row.append(play, info, del);
        return row;
    }

    async function render() {
        const token = ++refresh;
        try {
            const tracks = await transaction('tracks', 'readonly', tx => tx.objectStore('tracks').getAll());
            if (token !== refresh) return;
            tracks.sort((a,b) => b.saved - a.saved);
            count.textContent = tracks.length;
            list.replaceChildren(...tracks.map(rowFor));
            empty.hidden = tracks.length > 0;
            list.hidden = !tracks.length;
            root.dataset.ready = 'true';
            root.dispatchEvent(new CustomEvent('catalog', {detail: tracks}));
        } catch {
            report('Медиатека недоступна. Проверьте разрешение на хранение данных.', true);
        }
    }

    function inspect(file) {
        return new Promise((resolve,reject) => {
            const probe = document.createElement('video');
            const timer = setTimeout(() => finish(false), 15000);
            function finish(valid) {
                clearTimeout(timer);
                probe.onerror = probe.onloadedmetadata = null;
                if (valid) resolve({kind:probe.videoWidth ? 'video' : 'audio', duration:probe.duration});
                else reject(new Error('format'));
                URL.revokeObjectURL(probe.src);
                probe.removeAttribute('src');
                probe.load();
            }
            probe.preload = 'metadata';
            probe.onloadedmetadata = () => finish(true);
            probe.onerror = () => finish(false);
            probe.src = URL.createObjectURL(file);
        });
    }

    if (!popup) {
        const heading = node('div', 'library-heading');
        const title = node('h2', '', 'Медиатека');
        title.append(count);
        const add = node('button', 'library-add', 'Добавить файлы');
        const input = node('input', '');
        input.type = 'file';
        input.accept = 'audio/*,video/*,.mov,.mp4,.webm,.mp3,.m4a,.wav';
        input.hidden = input.multiple = true;
        add.onclick = () => input.click();
        input.onchange = async () => {
            const files = Array.from(input.files);
            input.value = '';
            add.disabled = true;
            let stored = 0, failed = '';
            for (const file of files) {
                report('Проверяем ' + file.name + '…');
                try {
                    const {kind,duration} = await inspect(file);
                    await store(file, kind, duration, identify(file,kind));
                    stored++;
                } catch (error) {
                    failed = error.message === 'format' ? 'Проверьте формат и кодек.' : storageError(error);
                }
            }
            add.disabled = false;
            if (stored) {
                channel.postMessage({updated:true});
                render();
            }
            report('Сохранено ' + stored + ' из ' + files.length + '. ' + failed, Boolean(failed));
        };
        heading.append(title, add, input);
        message.setAttribute('role', 'status');
        root.append(heading, node('p', 'library-caption', 'Копии доступны в плеере этого профиля после перезапуска.'), message);
    }
    stage.append(list, media);
    root.append(empty, stage);
    root.hidden = false;
    channel.onmessage = ({data}) => {
        if (data.removed) removed(data.removed);
        render();
    };
    window.addEventListener('pagehide', () => {
        generation++;
        stopPreview();
    });
    render();
    async function add(file) {
        const {kind,duration} = await inspect(file);
        const id = identify(file, kind);
        await store(file, kind, duration, id);
        channel.postMessage({updated:true});
        await render();
        return {id,kind};
    }
    const catalog = () => transaction('tracks', 'readonly', tx => tx.objectStore('tracks').getAll());
    return {save, add, catalog, channel, connect(select, remove) { selectTrack = select; removeTrack = remove; }};
})();
