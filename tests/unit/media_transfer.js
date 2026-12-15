(async () => {
    const get = selector => document.querySelector(selector);
    const audio = get('audio');
    const video = get('video');
    const until = performance.now() + 5000;
    while (performance.now() < until) {
        if (!document.hidden && !get('#split').hidden && !audio.seeking && !video.seeking && !get('.waveform').hidden) break;
        await new Promise(resolve => setTimeout(resolve, 40));
    }
    if (get('#clip').files[0]?.name !== 'Проверка длинного имени ролика.webm' ||
        get('#track').files[0]?.name !== 'Голос.wav' ||
        get('#repeat').getAttribute('aria-pressed') !== 'true' || get('#split').hidden ||
        !audio.paused || !video.paused || !audio.muted || !video.muted || audio.volume !== 0.7 ||
        Math.abs(audio.currentTime - 0.43) > 0.03 || Math.abs(video.currentTime - 0.43) > 0.03 ||
        get('.waveform').hidden || get('.waveform input').max !== '1') {
        return [document.hidden, document.body.innerText, video.currentTime, audio.currentTime, audio.volume, audio.muted];
    }
    get('#mute').click();
    if (audio.muted || !video.muted || audio.volume !== 0.7) return 'unmute';
    get('#split').click();
    if (!video.muted) return 'original video mute';
    video.muted = false;
    for (const button of document.querySelectorAll('.remove')) button.click();
    return true;
})()
