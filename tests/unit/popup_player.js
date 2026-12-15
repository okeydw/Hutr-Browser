(async samples => {
    const get = id => document.getElementById(id);
    const video = () => get('video-player');
    const audio = () => get('audio-player');
    const check = (ok, message) => { if (!ok) throw new Error(message); };
    async function until(fn, message) {
        const deadline = performance.now() + 3000;
        while (!fn()) {
            check(performance.now() < deadline, message);
            await new Promise(resolve => setTimeout(resolve, 20));
        }
    }
    function choose(kind, sample, name) {
        const input = get(kind + '-file');
        const data = new DataTransfer();
        const bytes = Uint8Array.from(atob(sample), c => c.charCodeAt(0));
        data.items.add(new File([bytes], name, {type:'video/webm'}));
        input.files = data.files;
        input.dispatchEvent(new Event('change'));
        check(!input.files.length, 'reselect same file');
    }
    const sound = () => choose('audio', samples.sound, 'Отдельная дорожка.webm');
    const picture = () => choose('video', samples.sound, 'Проверка длинного имени ролика.webm');
    try {
        get('player-tab').click();
        picture();
        await until(() => video().currentTime > 0, 'video playback');
        check(!video().muted && !video().hidden, 'native audio');
        get('repeat').click();
        check(video().loop, 'repeat video');
        sound();
        await until(() => audio().currentTime > 0.1 && video().currentTime > 0.1, 'play together');
        check(video().muted && !audio().muted && !video().loop && !audio().loop, 'joint audio and repeat');
        check(get('seek').max == Math.min(audio().duration,video().duration), 'duration');
        get('seek').value = String(Number(get('seek').max) - 0.25);
        get('seek').dispatchEvent(new Event('input'));
        await until(() => video().currentTime < 0.4 && audio().currentTime < 0.4 && !video().paused && !audio().paused, 'joint repeat');
        const old = audio().src;
        choose('audio', samples.silent, 'Без звука.webm');
        await until(() => !get('error').hidden, 'missing audio');
        check(get('error').textContent.includes('звуковой') && audio().src === old && !video().paused, 'keep audio');
        choose('audio', 'YWJjZA==', 'Ошибка.webm');
        await until(() => !get('error').hidden, 'invalid media');
        check(audio().src === old && !audio().paused, 'retain valid media');
        get('play').click();
        check(audio().paused && video().paused, 'pause');
        get('seek').value = '0.5';
        get('seek').dispatchEvent(new Event('input'));
        await until(() => !audio().seeking && !video().seeking, 'seek');
        check([audio(),video()].every(e => Math.abs(e.currentTime-0.5)<0.05), 'seek both');
        get('backward').click();
        await until(() => !audio().seeking && !video().seeking, 'rewind pair');
        check([audio(),video()].every(e => e.currentTime === 0 && e.paused), 'clamp rewind at zero');
        get('forward').click();
        await until(() => !audio().seeking && !video().seeking, 'advance pair');
        const target = Math.min(5, Number(get('seek').max));
        check([audio(),video()].every(e => Math.abs(e.currentTime-target)<0.05 && e.paused), 'clamp at shared end');
        get('backward').click();
        get('mute').click();
        check(audio().muted && video().muted, 'mute');
        get('mute').click();
        check(!audio().muted && video().muted && audio().volume === 0.7, 'unmute');
        get('remove-audio').click();
        check(!video().muted && video().paused && !audio().hasAttribute('src') && video().loop, 'restore video');
        sound();
        await until(() => audio().currentTime > 0.1 && video().muted, 'restore pair');
        get('remove-video').click();
        check(!audio().paused && audio().loop && !get('cover').hidden, 'keep audio');
        get('remove-audio').click();
        check(get('play').disabled && get('seek').disabled && get('repeat').getAttribute('aria-pressed') === 'false', 'reset');
        check(get('backward').disabled && get('forward').disabled, 'disable skip on reset');
        const wav = new Uint8Array(16044);
        const view = new DataView(wav.buffer);
        for (const [at,str] of [[0,'RIFF'],[8,'WAVEfmt '],[36,'data']]) wav.set(new TextEncoder().encode(str),at);
        for (const [at,n] of [[4,16036],[16,16],[24,8000],[28,16000],[40,16000]]) view.setUint32(at,n,true);
        for (const [at,n] of [[20,1],[22,1],[32,2],[34,16]]) view.setUint16(at,n,true);
        for (let i=0; i<8000; i++) {
            const envelope = Math.abs(Math.sin(i/610)) * (0.6 + 0.4 * Math.cos(i/73));
            view.setInt16(44 + 2*i, Math.round(16000 * envelope * Math.sin(i/6)), true);
        }
        const voice = () => {
            const files = new DataTransfer();
            files.items.add(new File([wav],'Голос.wav',{type:'audio/wav'}));
            get('audio-file').files = files.files;
            get('audio-file').dispatchEvent(new Event('change'));
        };
        voice();
        await until(() => audio().currentTime > 0 && audio().duration === 1, 'wav');
        const wave = document.querySelector('.waveform');
        await until(() => !wave.hidden, 'popup wave');
        get('play').click();
        const slider = wave.querySelector('input');
        slider.value = '0.65';
        slider.dispatchEvent(new Event('input'));
        check(Math.abs(audio().currentTime - 0.65) < 0.02 && !get('play').textContent.trim(), 'audio wave seek');
        get('forward').click();
        await until(() => !audio().seeking, 'advance to end');
        check(audio().currentTime === 1 && Number(slider.value) === 1, 'wave and audio at end');
        get('backward').click();
        await until(() => !audio().seeking, 'back to start');
        check(audio().currentTime === 0 && Number(slider.value) === 0, 'wave and audio at start');
        picture();
        await until(() => video().currentTime > 0 && video().muted && get('seek').max === '1', 'wav with video');
        await until(() => video().paused && audio().paused && video().currentTime === 0, 'shorter track ended');
        get('remove-video').click();
        get('remove-audio').click();
        sound();
        picture();
        await until(() => video().currentTime > 0.1 && audio().currentTime > 0.1, 'concurrent selection');
        get('play').click();
        await until(() => !wave.hidden, 'webm wave');
        voice();
        await until(() => audio().duration === 1 && !wave.hidden && audio().currentTime > 0.1, 'swap visible wave');
        get('play').click();
        slider.value = '0.43';
        slider.dispatchEvent(new Event('input'));
        await until(() => !video().seeking && !audio().seeking, 'scrub pair');
        check(Math.abs(video().currentTime - 0.43) < 0.02 && Math.abs(audio().currentTime - 0.43) < 0.02, 'wave seeks both');
        check(document.documentElement.scrollWidth <= innerWidth && document.body.scrollHeight <= 598, 'popup dimensions');
        return true;
    } catch (e) {
        return [String(e), document.body.innerText, video().currentTime, audio().currentTime];
    }
})
