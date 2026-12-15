(async samples => {
    const get = selector => document.querySelector(selector);
    const video = get('video');
    const audio = get('audio');
    const play = get('#play');
    const split = get('#split');
    const position = get('#position');
    const reuse = get('#reuse');
    const sound = audio.closest('section');
    const picture = video.closest('section');
    const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
    async function until(fn, name) {
        const deadline = performance.now() + 3000;
        while (!fn()) {
            if (performance.now() > deadline) throw new Error(name);
            await wait(25);
        }
    }
    function check(condition, message) {
        if (!condition) throw new Error(message);
    }
    function drop(element, ...files) {
        const dataTransfer = new DataTransfer();
        files.forEach(file => dataTransfer.items.add(file));
        const event = new DragEvent('drop', {bubbles: true, cancelable: true, dataTransfer});
        element.dispatchEvent(event);
        check(event.defaultPrevented, 'default drop');
    }
    function wave() {
        const bytes = new Uint8Array(16044);
        const view = new DataView(bytes.buffer);
        const put = (at, str) => bytes.set(new TextEncoder().encode(str),at);
        put(0,'RIFF'); put(8,'WAVEfmt '); put(36,'data');
        for (const [at,n] of [[4,16036],[16,16],[24,8000],[28,16000],[40,16000]]) view.setUint32(at,n,true);
        for (const [at,n] of [[20,1],[22,1],[32,2],[34,16]]) view.setUint16(at,n,true);
        for (let i=0; i<8000; i++) {
            const peak = i < 1600 ? 0 : (0.25 + 0.75 * Math.abs(Math.sin(i/690))) * (0.55 + 0.45 * Math.sin(i/83));
            view.setInt16(44 + 2*i, Math.round(30000 * peak * Math.sin(i/4)), true);
        }
        return new File([bytes], 'Синхронизация.wav', {type: 'audio/wav'});
    }
    function sample(data, name) {
        const bytes = Uint8Array.from(atob(data), c => c.charCodeAt(0));
        return new File([bytes], name, {type:'video/webm'});
    }
    try {
        const wav = wave();
        const input = get('#track');
        const files = new DataTransfer();
        files.items.add(wav);
        input.files = files.files;
        input.dispatchEvent(new Event('change'));
        await until(() => !audio.hidden && audio.duration === 1, 'sample wav');
        const waveBox = get('.waveform');
        const waveSlider = waveBox.querySelector('input');
        const canvas = waveBox.querySelector('canvas');
        await until(() => !waveBox.hidden && waveSlider.max === '1', 'wav waveform');
        const panel = get('#playback-monitor');
        const summary = panel.querySelector('summary');
        const peak = get('#file-peak');
        const meter = get('#file-meter');
        check(!panel.hidden && !panel.open && !monitor.stream, 'idle monitor');
        summary.click();
        await until(() => peak.textContent === 'Пауза' && get('#sync-stats').hidden, 'paused source');
        const pixels = canvas.getContext('2d').getImageData(0,0,canvas.width,canvas.height);
        const ink = (a,b) => {
            let count = 0;
            for(let y=0;y<canvas.height;y++) for(let x=Math.floor(a*canvas.width);x<b*canvas.width;x++) {
                if (pixels.data[(y*canvas.width+x)*4+3]) count++;
            }
            return count;
        };
        check(ink(0.25,0.4) > ink(0.02,0.17) * 2, 'real waveform peaks');
        const seekWave = at => {
            waveSlider.value = at;
            waveSlider.dispatchEvent(new Event('input'));
        };
        seekWave(0.34);
        await until(() => Math.abs(audio.currentTime - 0.34) < 0.01, 'wave seek without video');
        sound.querySelector('.remove').click();
        check(!input.files.length && audio.hidden && !audio.hasAttribute('src') && waveBox.hidden, 'remove audio');
        check(panel.hidden && !monitor.stream, 'empty monitor');
        const clip = sample(samples.sound, 'Тестовое видео.webm');
        const silent = sample(samples.silent, 'Без звука.webm');
        drop(picture, silent);
        await until(() => !video.hidden, 'silent video');
        check(reuse.hidden, 'hide reuse for silent video');
        check(peak.textContent === 'Нет дорожки' && !get('#frame-stats').hidden, 'silent monitor');
        drop(sound, silent);
        await until(() => sound.querySelector('.error'), 'reject silent video as sound');
        check(audio.hidden && get('.transport').hidden, 'empty audio');
        drop(picture, clip);
        await until(() => !video.hidden, 'valid video');

        check(!reuse.hidden, 'offer source audio');
        reuse.click();
        await until(() => !audio.hidden, 'reuse video sound');
        check(get('#track').files[0].name === clip.name, 'reused file');
        check(!get('.transport').hidden, 'preview with two video sources');

        drop(sound, wav);
        await until(() => !get('.transport').hidden && audio.duration === 1, 'separate track');
        const src = audio.src;
        drop(sound, wav, clip);
        check(audio.src === src, 'multi-file drop must preserve source');
        drop(sound, wav);
        await until(() => !get('.transport').hidden, 'reselect');
        video.playbackRate = 0.5;
        play.click();
        await until(() => video.currentTime > 0.1 && audio.currentTime > 0.1, 'play');
        check(video.muted && !audio.muted && !video.controls && audio.hidden, 'only selected audio');
        await until(() => meter.value > -60 && peak.textContent.endsWith('дБFS') &&
            get('#file-fps').textContent.endsWith('кадр/с'), 'live audio and video metrics');
        check(!get('#sync-stats').hidden && get('#file-drops').textContent.includes('Пропущено'), 'linked metrics');
        const captured = monitor.stream.getAudioTracks();
        summary.click();
        await until(() => !monitor.frame && !monitor.stream, 'closed monitor');
        check(captured.length && captured.every(t => t.readyState === 'ended') && !audio.paused, 'release analyzer only');
        summary.click();
        await until(() => monitor.stream, 'resume analyzer');
        const volume = get('#volume');
        for (const value of [0, 35]) {
            volume.value = value;
            volume.dispatchEvent(new Event('input'));
            check(audio.volume === value / 100 && audio.muted === !value && video.muted, 'linked volume');
            if (!value) await until(() => peak.textContent === 'Выключен' && meter.value === -60, 'mute monitor');
        }
        play.click();
        check(video.paused && audio.paused && !position.hidden, 'pause');
        check(!monitor.stream && peak.textContent === 'Пауза', 'release on pause');
        get('#speed').value = '1';
        get('#speed').dispatchEvent(new Event('change'));
        position.value = '0.5';
        position.dispatchEvent(new Event('input'));
        await until(() => !video.seeking && !audio.seeking, 'seek both');
        check(Math.abs(video.currentTime - 0.5) < 0.07 && Math.abs(audio.currentTime - 0.5) < 0.07, 'seek positions');
        play.click();
        await until(() => video.paused && audio.paused && video.currentTime < 0.05, 'stop at shorter track');
        split.click();
        check(!video.muted && video.controls && !audio.hidden && audio.controls, 'restore controls');
        const align = get('#align');
        const speed = get('#speed');
        const repeat = get('#repeat');
        const markIn = get('#mark-in');
        const markOut = get('#mark-out');
        const mute = get('#mute');
        const move = async seconds => {
            position.value = String(seconds);
            position.dispatchEvent(new Event('input'));
            await until(() => !video.seeking && !audio.seeking, 'seek clip');
        };
        video.playbackRate = 0.75;
        audio.playbackRate = 1.25;
        video.currentTime = 0.45;
        audio.currentTime = 1;
        await until(() => !audio.seeking && !video.seeking, 'end of audio');
        align.click();
        check(!get('#hint').hidden && get('#hint').classList.contains('error') && split.hidden, 'prevent empty overlap');
        audio.currentTime = 0.1;
        await until(() => !audio.seeking, 'offset audio');
        align.click();
        await until(() => !video.paused && !audio.paused && audio.currentTime > 0.19, 'aligned playback');
        play.click();
        check(align.hidden && !speed.hidden && !markIn.hidden && !get('.marks').hidden, 'aligned controls');
        check(Math.abs(video.currentTime - audio.currentTime - 0.35) < 0.12, 'preserve start positions');
        check(Math.abs(Number(position.max) - 0.9) < 0.02, 'overlap length');
        check(!waveBox.hidden && Math.abs(Number(waveSlider.max) - 0.9) < 0.02 && !play.textContent.trim(), 'aligned waveform and icon');
        seekWave(0.3);
        await until(() => !video.seeking && !audio.seeking, 'seek on aligned wave');
        check(Math.abs(video.currentTime - 0.75) < 0.035 && Math.abs(audio.currentTime - 0.4) < 0.035, 'wave seeks both sources');
        await until(() => get('#file-skew').textContent === '0 мс', 'compensate start positions');
        audio.currentTime = 0.56;
        await until(() => get('#file-leading').textContent === 'Звук впереди' &&
            get('#file-skew').classList.contains('warning'), 'show sound drift');
        await move(0.3);
        speed.value = '1.5';
        speed.dispatchEvent(new Event('change'));
        check(video.playbackRate === 1.5 && audio.playbackRate === 1.5, 'shared speed');
        mute.click();
        check(audio.muted && video.muted && Number(volume.value) === 0, 'mute');
        mute.click();
        check(!audio.muted && video.muted && Number(volume.value) === 35, 'unmute');
        await move(0.10);
        check(Math.abs(video.currentTime - 0.55) < 0.035 && Math.abs(audio.currentTime - 0.2) < 0.035, 'aligned seek');
        markIn.click();
        await move(0.20);
        markOut.click();
        check(get('#hint').classList.contains('error'), 'reject short interval');
        await move(0.65);
        markOut.click();
        check(!get('#hint').classList.contains('error') && !get('#reset').disabled, 'accept interval');
        await until(() => !video.seeking && !audio.seeking, 'mark-out returns to start');
        check(Math.abs(video.currentTime - 0.55) < 0.035, 'start after mark-out');
        check(get('#limits').getAttribute('visibility') === 'visible', 'show selected interval');
        check(Math.abs(parseFloat(get('.selection').getAttribute('width')) - 100 * 0.55 / 0.9) < 2, 'selected interval scale');
        repeat.click();
        check(repeat.getAttribute('aria-pressed') === 'true', 'loop enabled');
        play.click();
        await until(() => monitor.stream, 'loop monitor');
        const loopStream = monitor.stream;
        for (let i = 0; i < 2; i++) {
            await until(() => video.currentTime > 0.89, 'reach marker');
            await until(() => video.currentTime < 0.8 && !video.paused && !audio.paused, 'loop to marker');
            check(monitor.stream === loopStream, 'reuse analyzer while looping');
        }
        repeat.click();
        await until(() => video.paused && audio.paused && !video.seeking && !audio.seeking, 'finish fragment');
        check(Math.abs(video.currentTime - 0.55) < 0.035 && Math.abs(audio.currentTime - 0.2) < 0.035, 'both back at marker');
        get('#reset').click();
        check(get('#reset').disabled && get('#mark-in span').textContent === '0:00,00', 'reset marks');
        check(get('#limits').getAttribute('visibility') === 'hidden', 'hide selected interval');
        split.click();
        check(!align.hidden && speed.hidden && video.playbackRate === 0.75 && audio.playbackRate === 1.25, 'restore rates');
        video.playbackRate = audio.playbackRate = 1;
        video.currentTime = audio.currentTime = 0;
        await until(() => !video.seeking && !audio.seeking, 'rewind sources');
        play.click();
        await until(() => !video.paused && !audio.paused, 'replay');
        repeat.click();
        drop(sound, new File(['invalid'], 'Ошибка.mp3', {type:'audio/mpeg'}));
        await until(() => sound.querySelector('.error'), 'invalid audio');
        check(video.paused && !video.muted && video.controls && get('.transport').hidden, 'replacement cancels joint playback');
        drop(sound, wav);
        await until(() => !get('.transport').hidden, 'recover');
        check(repeat.getAttribute('aria-pressed') === 'false' && get('#reset').disabled, 'replacement clears loop');
        input.blur();
        play.click();
        await until(() => !video.paused && !audio.paused, 'pause for layout');
        play.click();
        await move(0.15);
        markIn.click();
        await move(0.8);
        markOut.click();
        await move(0.45);
        repeat.click();
        return true;
    } catch (error) {
        return [String(error), video.duration, audio.duration, video.currentTime, audio.currentTime, document.body.innerText];
    }
})
