(async () => {
    const get = id => document.getElementById(id);
    async function until(fn, message) {
        const deadline = performance.now() + 4500;
        while (!fn()) {
            if (performance.now() > deadline) throw new Error(message);
            await new Promise(resolve => setTimeout(resolve, 40));
        }
    }
    const canvas = document.createElement('canvas');
    canvas.width = 480;
    canvas.height = 270;
    const ctx = canvas.getContext('2d');
    const color = ctx.createLinearGradient(0, 0, canvas.width, canvas.height);
    color.addColorStop(0, '#1d4788');
    color.addColorStop(1, '#121c29');
    let drawing = true;
    const paint = setInterval(() => {
        if (!drawing) return;
        ctx.fillStyle = color;
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        ctx.fillStyle = 'white';
        ctx.textAlign = 'center';
        ctx.font = '22px Manrope';
        ctx.fillText('Тестовый сигнал', 240, 135);
        ctx.fillRect(performance.now() / 8 % 480, 170, 20, 3);
    }, 40);
    const audio = new AudioContext();
    const oscillator = audio.createOscillator();
    const gain = audio.createGain();
    const destination = audio.createMediaStreamDestination();
    gain.gain.value = 0.25;
    oscillator.connect(gain).connect(destination);
    oscillator.start();
    await audio.resume();
    const picture = canvas.captureStream(25);
    const sound = destination.stream;
    const secondPicture = picture.clone();
    const secondSound = sound.clone();
    const requested = [];
    const graph = get('peaks');
    const hasGraph = () => graph.getContext('2d').getImageData(0, 0, graph.width, graph.height).data.some(value => value);
    Object.defineProperty(navigator, 'mediaDevices', {configurable:true, value:{
        enumerateDevices: async () => ['video','audio'].flatMap(kind => [1,2].map(n => ({
            kind:kind + 'input', deviceId:kind + n, label:(kind === 'video' ? 'Камера' : 'Микрофон') + ' ' + n
        }))),
        getUserMedia: async opts => {
            const kind = Object.keys(opts).join();
            const selected = opts[kind].deviceId?.exact;
            requested.push(selected || kind);
            if (selected === 'audio2') return secondSound;
            if (selected === 'video2') return secondPicture;
            return opts.video ? picture : sound;
        }
    }});
    window.finishSignalTest = async () => {
        const listen = get('listen');
        if (listen.getAttribute('aria-pressed') !== 'false') return false;
        gain.gain.value = 0;
        await until(() => get('level').value === -60, 'silent audio before monitoring');
        listen.click();
        if (listen.getAttribute('aria-pressed') !== 'true') return false;
        for (const kind of ['video','audio']) {
            const select = get(kind + '-input');
            if (select.hidden || select.options.length !== 3 || select.disabled) return false;
            select.value = kind + '2';
            select.dispatchEvent(new Event('change'));
            await until(() => !get(kind + '-signal').hidden, 'device switch ' + kind);
        }
        if (picture.active || sound.active || get('camera').srcObject !== secondPicture ||
            listen.getAttribute('aria-pressed') !== 'false') return false;
        clearInterval(paint);
        get('check-video').click();
        get('check-audio').click();
        oscillator.stop();
        await audio.close();
        const stopped = !hasGraph() && !secondPicture.active && !secondSound.active && !get('camera').srcObject &&
            get('level').value === -60 && get('audio-signal').hidden && get('video-signal').hidden;
        const preview = get('camera');
        const retry = get('check-video');
        const status = () => get('video-state').textContent;
        try {
            navigator.mediaDevices.getUserMedia = async () => { throw new DOMException('Permission denied', 'NotAllowedError'); };
            get('check-audio').click();
            await until(() => !get('audio-settings').hidden, 'permission settings');
            navigator.mediaDevices.getUserMedia = async () => { throw new DOMException('Permission denied by system', 'NotAllowedError'); };
            retry.click();
            await until(() => status().includes('систем'), 'system denial');
            const blocked = canvas.captureStream(25);
            navigator.mediaDevices.getUserMedia = async () => blocked;
            preview.play = async () => { throw new DOMException('', 'NotAllowedError'); };
            retry.click();
            await until(() => status().includes('Не удалось запустить предпросмотр'), 'preview error mislabeled as capture denial');
            if (blocked.active || preview.srcObject) return false;
            delete preview.play;
            const recovered = canvas.captureStream(25);
            navigator.mediaDevices.getUserMedia = async () => recovered;
            retry.click();
            ctx.fillRect(0, 0, 10, 10);
            await until(() => status().includes('Включено'), 'retry after preview failure');
            retry.click();
            const late = canvas.captureStream(25);
            let deliver;
            navigator.mediaDevices.getUserMedia = () => new Promise(resolve => { deliver = resolve; });
            retry.click();
            retry.click();
            deliver(late);
            await until(() => !late.active, 'cancelled pending capture');
            return stopped && !recovered.active && get('audio-signal').hidden && requested.join() === 'video,audio,video2,audio2';
        } finally {
            delete preview.play;
            delete navigator.mediaDevices;
        }
    };
    try {
        if (!get('video-input').hidden || !get('audio-input').hidden) throw new Error('device list before permission');
        if (get('page-language').textContent !== navigator.language || get('page-dnt').textContent !== 'Включён' ||
            !get('page-cookies').textContent || !get('page-online').textContent || !get('page-zoom').textContent.includes('%')) {
            throw new Error('page state');
        }
        const sample = get('sample-url');
        const url = sample.value;
        const check = value => { sample.value = value; get('test-link').click(); };
        check('https://example.org/?utm_source=one&utm_source=two&%67clid=a&q=x%20y#top');
        if (get('original-url').textContent !== sample.value || get('original-url').querySelectorAll('mark').length !== 3 ||
            get('clean-url').textContent !== 'https://example.org/?q=x%20y#top') throw new Error('link comparison');
        check('https://example.org/?sig=a&gclid=b');
        if (!get('link-before').hidden || !get('clean-url').textContent.includes('без изменений')) throw new Error('protected link');
        check(url);
        get('check-video').click();
        get('check-audio').click();
        await until(() => get('video-rate').textContent.includes('кадр/с'), 'frames');
        await until(() => Math.abs(get('level').value + 12) < 1, 'quarter amplitude');
        gain.gain.value = 1;
        await until(() => get('audio-hint').textContent.includes('предела'), 'loud');
        gain.gain.value = 0;
        drawing = false;
        await until(() => get('audio-hint').textContent.includes('тихо'), 'silence');
        await until(() => get('video-rate').textContent.includes('Нет новых кадров'), 'stalled preview');
        drawing = true;
        gain.gain.value = 0.125;
        await until(() => Math.abs(get('level').value + 18) < 1, 'recovery');
        await until(() => get('video-rate').textContent.includes('кадр/с'), 'resumed preview');
        return hasGraph() && !get('video-signal').hidden && !get('audio-signal').hidden &&
            get('camera').videoWidth === 480 && get('audio-peak').textContent.includes('дБFS');
    } catch (e) {
        return [String(e), document.body.innerText];
    }
})()
