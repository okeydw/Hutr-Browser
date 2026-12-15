(async () => {
    const get = selector => document.querySelector(selector);
    const video = get('video');
    video.currentTime = 0;
    video.playbackRate = 0.5;
    get('#play').click();
    if (get('#repeat').getAttribute('aria-pressed') !== 'true') get('#repeat').click();
    const until = performance.now() + 4500;
    while (performance.now() < until) {
        if (get('#file-meter').value > -60 && get('#file-fps').textContent.endsWith('кадр/с') &&
            get('#file-skew').textContent.endsWith('мс') && !video.paused) return true;
        await new Promise(resolve => setTimeout(resolve, 25));
    }
    return [document.hidden, get('#playback-monitor').innerText, video.currentTime];
})()
