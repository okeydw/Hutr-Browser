(async sample => {
    const url = chrome.runtime.getURL('media.html');
    const mediaTabs = () => chrome.extension.getViews({type:'tab'}).filter(w => w.location.href === url);
    const existing = mediaTabs()[0];
    const current = await chrome.tabs.getCurrent();
    const wait = async (test, reason) => {
        const deadline = performance.now() + 7000;
        while (!test()) {
            if (performance.now() > deadline) throw new Error(reason);
            await new Promise(resolve => setTimeout(resolve, 50));
        }
    };
    const transfer = async kind => {
        await chrome.tabs.update(current.id, {active:true});
        const input = document.getElementById(kind + '-file');
        const files = new DataTransfer();
        files.items.add(new File([Uint8Array.from(atob(sample), c => c.charCodeAt(0))],
            kind + '.webm', {type:'video/webm'}));
        input.files = files.files;
        input.dispatchEvent(new Event('change'));
        const player = () => document.getElementById(kind + '-player');
        await wait(() => !player().paused && player().currentTime > 0.1, 'source playback');
        document.querySelector('#repeat').click();
        document.querySelector('.full-player').click();
        await wait(() => document.querySelector('#play').disabled && !document.querySelector('.full-player').hasAttribute('aria-busy'), 'release menu');
        const next = mediaTabs().find(w => w !== existing);
        if (!next || mediaTabs().length !== 2) throw new Error('one additional tab');
        const doc = next.document;
        const track = doc.querySelector(kind);
        await wait(() => track.loop && !track.paused && track.currentTime > 0 && !doc.querySelector('.waveform').hidden, 'resume ' + kind);
        if (!track.muted || track.volume !== 0.7 || doc.querySelector('.waveform').parentElement !== track.parentElement) {
            throw new Error('volume or waveform');
        }
        track.closest('section').querySelector('.remove').click();
        return next;
    };
    try {
        if (await transfer('audio') !== await transfer('video')) return 'empty tab was not reused';
        const original = existing.document;
        return original.querySelector('#track').files[0].name === 'Синхронизация.wav' &&
            original.querySelector('#repeat').getAttribute('aria-pressed') === 'true' &&
            Math.abs(original.querySelector('audio').currentTime - 0.45) < 0.03;
    } catch (error) {
        return [String(error), document.body.innerText, mediaTabs().map(w => w.document.body.innerText)];
    }
})
