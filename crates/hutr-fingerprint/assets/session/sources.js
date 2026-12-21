'use strict';

(() => {
    const key = 'hutr.sources.v1';
    const page = chrome.runtime.getURL('output.html');
    const live = fetch('profile.json', {cache:'no-store'}).then(r => r.json()).then(p => p.liveInputs === true).catch(() => false);
    const el = id => document.getElementById(id);
    const load = () => {
        try { return JSON.parse(localStorage.getItem(key)) || {}; }
        catch { return {}; }
    };
    const output = () => chrome.extension.getViews({type:'tab'}).find(view =>
        view.location.pathname === '/output.html' && view.hutrOutput)?.hutrOutput;

    if (location.pathname === '/output.html') {
        const picture = el('picture'), sound = el('sound'), resume = el('resume-output');
        const error = el('output-error');
        const context = new AudioContext({sampleRate:48000});
        const meter = context.createAnalyser();
        meter.fftSize = 512;
        const samples = new Float32Array(meter.fftSize);
        const volume = context.createGain();
        const mix = context.createMediaStreamDestination();
        volume.connect(meter);
        meter.connect(mix);
        const inputs = [picture, sound].map(media => ({
            media, input:context.createMediaElementSource(media), id:'', revision:0
        }));
        const camera = new VideoSource();
        const stream = new MediaStream([camera.track, ...mix.stream.getAudioTracks()]);
        let paused = false, closed = false, warning = '';
        const owner = chrome.tabs.getCurrent();
        function release(slot) {
            slot.revision++;
            slot.id = '';
            slot.silent = false;
            slot.input.disconnect();
            const media = slot.media;
            media.pause();
            media.onloadeddata = media.onerror = null;
            if (media === picture) camera.clear();
            if (media.src) URL.revokeObjectURL(media.src);
            media.removeAttribute('src');
            media.load();
        }
        function play(media) {
            if (paused || !media.src) return;
            media.play().catch(e => {
                if (e.name !== 'AbortError' && !paused && !closed) resume.hidden = false;
            });
        }
        function playback(value) {
            paused = value;
            resume.hidden = true;
            if (!paused) context.resume().catch(() => { resume.hidden = false; });
            for (const {media} of inputs) paused ? media.pause() : play(media);
        }
        resume.onclick = () => playback(false);
        async function replace(slot, id) {
            if (slot.id === id) return;
            release(slot);
            if (!id) return;
            const revision = slot.revision;
            slot.id = id;
            const fail = () => {
                if (revision !== slot.revision) return;
                release(slot);
                warning = 'Источник недоступен. Выберите другой файл в Hutr.';
            };
            try {
                const blob = await mediaLibrary.read(id);
                if (revision !== slot.revision) return;
                if (!blob) return fail();
                const media = slot.media;
                media.onerror = fail;
                media.onloadeddata = () => {
                    if (revision !== slot.revision) return;
                    const capture = media.captureStream();
                    const tracks = capture.getVideoTracks();
                    if (media === picture) {
                        if (!tracks.length) return fail();
                        camera.use(tracks[0]).catch(fail);
                    } else tracks.forEach(t => t.stop());
                    const audio = capture.getAudioTracks();
                    slot.silent = !audio.length;
                    audio.forEach(t => t.stop());
                };
                media.src = URL.createObjectURL(blob);
                play(media);
            } catch { fail(); }
        }
        function apply() {
            if (closed) return;
            const {camera = '', mic = '', gain = 70} = load();
            warning = '';
            const follow = mic === 'follow' || mic === camera;
            replace(inputs[0], camera);
            replace(inputs[1], follow ? '' : mic);
            for (const slot of inputs) slot.input.disconnect();
            if (mic) inputs[follow ? 0 : 1].input.connect(volume);
            volume.gain.value = Math.max(0, Math.min(1, gain / 100));
        }
        function shutdown() {
            if (closed) return;
            closed = true;
            inputs.forEach(release);
            camera.device?.close();
            camera.close();
            mix.stream.getTracks().forEach(track => track.stop());
            context.close().catch(() => {});
            delete window.hutrOutput;
        }
        window.addEventListener('pagehide', shutdown);
        window.addEventListener('storage', event => { if (event.key === key) apply(); });
        mediaLibrary.channel.addEventListener('message', ({data}) => {
            if (!data.removed) return;
            const settings = load();
            if (settings.camera === data.removed) settings.camera = '';
            if (settings.mic === data.removed || (!settings.camera && settings.mic === 'follow')) settings.mic = '';
            localStorage.setItem(key, JSON.stringify(settings));
            if (!settings.camera && !settings.mic) window.hutrOutput?.stop();
            else apply();
        });
        const ticket = JSON.parse(localStorage.getItem(key + '.start') || 'null');
        if (!ticket || ticket.id !== location.hash.slice(1) || Date.now() - ticket.at > 15000 || output()) {
            shutdown();
            error.textContent = 'Для запуска откройте Hutr → Источники.';
            return;
        }
        localStorage.removeItem(key + '.start');
        history.replaceState(null, '', page);
        let failed = false;
        live.then(async enabled => {
            if (closed) return;
            if (!enabled) return meter.connect(context.destination);
            camera.device = new DeviceOutput();
            try { await camera.device.open(context, meter); }
            catch { failed = true; }
        });
        window.hutrOutput = {
            get stream() { return stream; },
            get hasVideo() { return !!camera.input; },
            get paused() { return paused; },
            get message() {
                if (failed || camera.device?.audioError || camera.device?.videoError) return 'Нет связи с виртуальными устройствами профиля.';
                if (!resume.hidden) return 'Нажмите «Начать воспроизведение» на вкладке выхода.';
                if (warning) return warning;
                const {mic, camera:videoId} = load();
                const soundSlot = inputs[mic === 'follow' || mic === videoId ? 0 : 1];
                return mic && soundSlot.silent ? 'У выбранного файла нет звуковой дорожки.' : '';
            },
            level() {
                meter.getFloatTimeDomainData(samples);
                let peak = 0;
                for (const value of samples) peak = Math.max(peak, Math.abs(value));
                return peak;
            },
            toggle() { playback(!paused); },
            async show() {
                const tab = await owner;
                if (!tab) return;
                await chrome.tabs.update(tab.id, {active:true});
                await chrome.windows.update(tab.windowId, {focused:true});
            },
            async stop() {
                shutdown();
                const tab = await owner;
                if (tab) await chrome.tabs.remove(tab.id);
                else window.close();
            }
        };
        apply();
        playback(false);
        return;
    }

    const camera = el('source-camera'), mic = el('source-mic'), gain = el('source-volume');
    live.then(enabled => {
        el('source-hint').textContent = enabled
            ? 'На сайте разрешите доступ к камере и микрофону Hutr. Сменить файл можно во время звонка.'
            : 'Только предпросмотр. Для передачи на сайт включите виртуальную камеру и микрофон в изолированном профиле без стартовых файлов.';
    });
    const start = el('source-start'), stop = el('source-stop'), show = el('source-show');
    const preview = el('source-preview'), status = el('source-status'), message = el('source-message');
    const upload = el('source-upload'), plus = el('source-add');
    let catalog = [], pending = false, notice = '';
    function render(list) {
        catalog = list;
        const saved = load();
        camera.replaceChildren(new Option('Без видео', ''));
        mic.replaceChildren(new Option('Без звука', ''), new Option('Звук текущего видео', 'follow'));
        for (const track of list) {
            if (track.kind === 'video') camera.add(new Option(track.name, track.id));
            mic.add(new Option(track.name, track.id));
        }
        camera.value = saved.camera || '';
        mic.value = saved.mic || '';
        if (!camera.value) camera.value = '';
        if (!mic.value || (!camera.value && mic.value === 'follow')) mic.value = '';
        gain.value = saved.gain ?? 70;
        update();
    }
    function update() {
        const active = output();
        const selected = camera.value || mic.value;
        mic.options[1].disabled = !camera.value;
        gain.disabled = !mic.value;
        el('source-percent').value = gain.value + '%';
        start.disabled = pending || !selected;
        start.textContent = active ? (active.paused ? 'Продолжить' : 'Пауза') : 'Запустить';
        stop.disabled = show.disabled = !active;
        status.textContent = active ? (active.paused ? 'Пауза' : active.message ? 'Проверьте выход' : 'Выход включён') : 'Выключено';
        status.classList.toggle('on', Boolean(active && !active.paused && !active.message));
        const stream = active?.stream;
        const video = active?.hasVideo && stream?.getVideoTracks()[0];
        if (preview.srcObject !== (video ? stream : null)) preview.srcObject = video ? stream : null;
        preview.hidden = !video;
        el('source-placeholder').hidden = !!video;
        el('source-placeholder').textContent = !selected ? 'Выберите файл для трансляции' :
            !active ? 'Готово к запуску' : camera.value ? 'Подготовка видео…' : 'Только звук';
        el('source-meter').value = active?.level() || 0;
        if (!pending) message.textContent = notice || active?.message || '';
    }
    function save() {
        notice = '';
        if (!camera.value && mic.value === 'follow') mic.value = '';
        localStorage.setItem(key, JSON.stringify({camera:camera.value, mic:mic.value, gain:Number(gain.value)}));
        if (!camera.value && !mic.value) output()?.stop();
        update();
    }
    camera.onchange = mic.onchange = gain.oninput = save;
    el('media-library').addEventListener('catalog', e => render(e.detail));
    mediaLibrary.catalog().then(render).catch(() => { notice = 'Не удалось прочитать медиатеку.'; });
    plus.onclick = () => upload.click();
    upload.onchange = async () => {
        const files = Array.from(upload.files);
        upload.value = '';
        pending = plus.disabled = true;
        let failures = 0;
        for (const file of files) {
            message.textContent = 'Добавляем ' + file.name;
            try {
                const {id,kind} = await mediaLibrary.add(file);
                if (!output()) {
                    if (kind === 'video' && !camera.value) camera.value = id;
                    if (kind === 'audio' && !mic.value) mic.value = id;
                    save();
                }
            } catch { failures++; }
        }
        pending = plus.disabled = false;
        notice = failures ? 'Не удалось добавить файлов — ' + failures : '';
        update();
    };
    start.onclick = async () => {
        const active = output();
        notice = '';
        if (active) return active.toggle();
        const id = crypto.randomUUID();
        localStorage.setItem(key + '.start', JSON.stringify({id, at:Date.now()}));
        pending = true;
        update();
        try {
            await chrome.tabs.create({url:page + '#' + id, active:true});
        } catch {
            localStorage.removeItem(key + '.start');
            notice = 'Не удалось открыть вкладку выхода.';
        } finally { pending = false; }
    };
    stop.onclick = () => { output()?.stop(); update(); };
    show.onclick = () => output()?.show();
    el('sources-tab').addEventListener('click', () => {
        pause();
        render(catalog);
    });
    if (output()) el('sources-tab').click();
    const interval = setInterval(() => {
        if (!el('sources-pane').hidden) update();
        else if (preview.srcObject) preview.srcObject = null;
    }, 100);
    window.addEventListener('pagehide', () => { clearInterval(interval); preview.srcObject = null; });
})();
