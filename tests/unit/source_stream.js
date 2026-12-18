(async (phase, samples, live) => {
    const get = id => document.getElementById('source-' + id);
    const until = async (test, label) => {
        const end = performance.now() + 5500;
        while (!test()) {
            if (performance.now() > end) throw new Error(label);
            await new Promise(resolve => setTimeout(resolve, 50));
        }
    };
    const set = (id, value) => {
        get(id).value = value;
        get(id).dispatchEvent(new Event('change'));
    };
    const output = () => chrome.extension.getViews({type:'tab'}).find(v => v.hutrOutput);
    try {
        document.getElementById('sources-tab').click();
        if (phase === 'start') {
            const data = new DataTransfer();
            for (const [i, sample] of samples.entries()) {
                let part = Uint8Array.from(atob(sample), c=>c.charCodeAt(0));
                if (live && i === 1) {
                    const canvas = document.createElement('canvas');
                    canvas.width = 320;
                    canvas.height = 180;
                    const draw = canvas.getContext('2d');
                    const stream = canvas.captureStream(20);
                    const recorder = new MediaRecorder(stream, {mimeType:'video/webm;codecs=vp8'});
                    const encoded = new Promise(resolve => recorder.ondataavailable = e => resolve(e.data));
                    recorder.start();
                    for (let frame=0;frame<14;frame++) {
                        draw.fillStyle = '#00ee20';
                        draw.fillRect(0,0,320,180);
                        await new Promise(resolve=>setTimeout(resolve,55));
                    }
                    recorder.stop();
                    part = await encoded;
                    stream.getTracks().forEach(t=>t.stop());
                }
                data.items.add(new File([part],
                    'source-' + i + '.webm', {type:'video/webm'}));
            }
            get('upload').files = data.files;
            get('upload').dispatchEvent(new Event('change'));
            await until(() => get('camera').options.length === 3 && !get('start').disabled, 'files');
            set('mic','follow');
            get('start').click();
            await until(() => output(), 'output');
            await until(() => get('preview').videoWidth > 0, 'preview');
            await until(() => get('meter').value > 0, 'sound');
        } else if (phase === 'change') {
            await until(() => get('mic').value === 'follow' && get('preview').videoWidth, 'change');
            const first = get('camera').value;
            set('camera', [...get('camera').options].find(o => o.value && o.value !== first).value);
            await until(() => get('message').textContent.includes('нет звуковой'), 'changed to silent video');
        } else if (phase === 'audio') {
            await until(() => get('camera').options.length === 3, 'catalog');
            set('mic', [...get('camera').options].find(o => o.textContent.includes('source-0')).value);
            await until(() => get('meter').value > 0, 'independent audio');
        } else {
            set('mic','follow');
            const original = [...get('camera').options].find(o => o.textContent.includes('source-0'));
            if (original && original.value !== get('camera').value) set('camera',original.value);
            await until(() => get('mic').value === 'follow' && get('preview').videoWidth, 'reopen');
            const first = get('camera').value;
            const other = [...get('camera').options].find(o => o.value && o.value !== first);
            set('mic', first);
            const old = get('preview').srcObject;
            const ids = old.getTracks().map(t => t.id);
            set('camera', other.value);
            await until(() => output().document.querySelector('#picture').currentTime > 0 &&
                get('preview').videoWidth && get('meter').value > 0, 'switch');
            if (old !== get('preview').srcObject || !old.getTracks().every((t,i) => t.id === ids[i] && t.readyState === 'live')) {
                throw new Error('device tracks changed');
            }
            get('start').click();
            await until(() => output().hutrOutput.paused, 'pause');
            get('start').click();
            await until(() => !output().hutrOutput.paused, 'resume');
            set('mic','');
            await until(() => get('meter').value === 0, 'mute');
            set('mic','follow');
            await until(() => get('message').textContent.includes('нет звуковой'), 'silent track');
            set('mic',first);
            await until(() => get('meter').value > 0, 'restore audio');
            const erase = name => [...document.querySelectorAll('.library-track')].find(row =>
                row.querySelector('bdi').textContent === name).querySelector('.library-delete').click();
            erase('source-1.webm');
            await until(() => !get('camera').value && get('preview').hidden && get('meter').value > 0, 'remove video');
            get('stop').click();
            await until(() => !output() && get('preview').hidden, 'stop');
        }
        return true;
    } catch (e) {
        return [String(e), get('message').textContent, get('status').textContent, output()?.document.body.innerText];
    }
})
