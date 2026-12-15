(async (phase, sample) => {
    const get = selector => document.querySelector(selector);
    const rows = () => [...document.querySelectorAll('.library-track')];
    const byName = name => rows().find(row => row.querySelector('bdi').textContent === name);
    const video = 'Проверка длинного имени файла в медиатеке профиля.webm';
    const audio = 'Тест.wav';
    const upload = (input, ...files) => {
        const data = new DataTransfer();
        files.forEach(file => data.items.add(file));
        input.files = data.files;
        input.dispatchEvent(new Event('change'));
    };
    const movie = name => new File([Uint8Array.from(atob(sample), c => c.charCodeAt(0))], name, {type:'video/webm'});
    const until = async (test, message) => {
        const limit = performance.now() + 5000;
        while (!test()) {
            if (performance.now() > limit) throw new Error(message);
            await new Promise(done => setTimeout(done, 30));
        }
    };
    try {
        await until(() => get('#media-library')?.dataset.ready === 'true','library initialization');
        if (phase === 'empty') return !rows().length && !get('.library-empty').hidden;
        if (phase === 'import') {
            const wav = new Uint8Array(16044);
            const view = new DataView(wav.buffer);
            for (const [at,str] of [[0,'RIFF'],[8,'WAVEfmt '],[36,'data']]) wav.set(new TextEncoder().encode(str),at);
            for (const [at,n] of [[4,16036],[16,16],[24,8000],[28,16000],[40,16000]]) view.setUint32(at,n,true);
            for (const [at,n] of [[20,1],[22,1],[32,2],[34,16]]) view.setUint16(at,n,true);
            upload(get('#media-library input'), movie(video), new File([wav],audio,{type:'audio/wav'}),
                new File(['bad data'],'broken.wav',{type:'audio/wav'}));
            await until(() => rows().length === 2 && get('.library-error')?.textContent.includes('2 из 3'), 'multiple files with invalid');
            byName(audio).querySelector('button').click();
            await until(() => get('.library-media audio')?.currentTime > 0, 'play audio');
            byName(video).querySelector('button').click();
            await until(() => get('.library-media video')?.currentTime > 0, 'play video');
            return !get('.library-media video').muted && !get('.library-media audio');
        }
        if (phase === 'popup') {
            get('#player-tab').click();
            get('.library-drawer').open = true;
            if (rows().length !== 2) throw new Error('restore');
            byName(video).querySelector('button').click();
            await until(() => get('#video-player').currentTime > 0, 'play from popup');
            upload(get('#audio-file'), movie('Звук из видео.webm'));
            await until(() => rows().length === 3 && get('#audio-player').currentTime > 0, 'save audio from popup');
            get('.library-drawer').open = true;
            byName(video).querySelector('.library-delete').click();
            await until(() => rows().length === 2 && !get('#video-player').hasAttribute('src'), 'delete playing video');
            return Boolean(byName(audio));
        }
        if (phase === 'verify') {
            if (rows().length !== 2 || !byName('Звук из видео.webm')) throw new Error('saved from popup');
            byName('Звук из видео.webm').querySelector('button').click();
            await until(() => get('.library-media audio')?.currentTime > 0, 'stored sound');
            for (const left of [1,0]) {
                get('.library-delete').click();
                await until(() => rows().length === left, 'delete');
            }
            return !get('.library-media audio') && !get('.library-empty').hidden;
        }
    } catch (error) {
        return [String(error), document.body.innerText];
    }
})
