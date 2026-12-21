'use strict';

const video = document.querySelector('video');
const audio = document.querySelector('audio');
const reuse = document.querySelector('#reuse');
const transport = document.querySelector('.transport');
const position = document.querySelector('#position');
const elapsed = document.querySelector('.elapsed');
const limits = document.querySelector('#limits');
const selection = limits.querySelector('.selection');
const beginLine = document.querySelector('#begin-line');
const endLine = document.querySelector('#end-line');
const clock = document.querySelector('#clock');
const volume = document.querySelector('#volume');
const play = document.querySelector('#play');
const split = document.querySelector('#split');
const hint = document.querySelector('#hint');
const align = document.querySelector('#align');
const mute = document.querySelector('#mute');
const speed = document.querySelector('#speed');
const marks = document.querySelector('.marks');
const markIn = document.querySelector('#mark-in');
const markOut = document.querySelector('#mark-out');
const reset = document.querySelector('#reset');
const repeat = document.querySelector('#repeat');
const sources = new Map();
let timeline = new MediaTimeline(video, audio);
let joined = false;
let running = false;
let previous;
let revision = 0;
let frame = 0;
let incoming;
const monitor = new PlaybackMonitor(video, audio, () => ({
    clip: sources.get(video), track: sources.get(audio), timeline: joined ? timeline : null
}));
function waveSource() {
    return sources.get(audio)?.ready ? audio : video;
}
const waveform = new Waveform(() => joined ? {
    position:timeline.current, duration:timeline.duration, offset:timeline.audioStart,
    begin:timeline.begin, end:timeline.end, playing:running
} : {position:waveSource().currentTime, duration:waveSource().duration, playing:!waveSource().paused}, at => {
    if (joined) seekTogether(at);
    else waveSource().currentTime = at;
});
const jointBar = position.parentElement;
for (const player of [audio, video]) {
    for (const event of ['play','pause','seeked','durationchange','ended']) {
        player.addEventListener(event, () => { if (player === waveSource()) waveform.update(); });
    }
}

function time(seconds, precise = false) {
    if (!Number.isFinite(seconds)) return '';
    const n = Math.round(seconds * 100);
    const minutes = Math.floor(n / 6000);
    const whole = minutes + ':' + String(Math.floor(n / 100) % 60).padStart(2, '0');
    return precise ? whole + ',' + String(n % 100).padStart(2, '0') : whole;
}

function percent(seconds) {
    return 100 * seconds / timeline.duration + '%';
}

function showSelection() {
    const active = timeline.begin > 0 || timeline.end < timeline.duration;
    limits.setAttribute('visibility', active ? 'visible' : 'hidden');
    if (!active) return;
    selection.setAttribute('x', percent(timeline.begin));
    selection.setAttribute('width', percent(timeline.end - timeline.begin));
    for (const [line, at] of [[beginLine, timeline.begin], [endLine, timeline.end]]) {
        line.setAttribute('x1', percent(at));
        line.setAttribute('x2', percent(at));
    }
}

function progress() {
    const at = timeline.current;
    if (!position.hidden) {
        position.value = at;
        position.setAttribute('aria-valuetext', time(at, true));
        elapsed.setAttribute('width', percent(at));
    }
    clock.textContent = [time(at, true), time(timeline.duration, true)].filter(Boolean).join(' / ');
}

function display() {
    monitor.update();
    const duration = timeline.duration;
    const known = Number.isFinite(duration) && duration > 0;
    position.parentElement.hidden = position.hidden = marks.hidden = !joined || !known;
    if (known) {
        position.max = duration;
        showSelection();
        markIn.querySelector('span').textContent = time(timeline.begin, true);
        markOut.querySelector('span').textContent = time(timeline.end, true);
    }
    const label = !joined ? 'Воспроизвести вместе' : running ? 'Пауза' : 'Воспроизвести';
    play.setAttribute('aria-label', label);
    play.title = label;
    play.querySelector('path').setAttribute('d', running ? 'M6 4h4v16H6zM14 4h4v16h-4z' : 'M6 4l13 8-13 8Z');
    align.hidden = joined;
    if (joined && waveform.box.parentElement !== transport) jointBar.before(waveform.box);
    if (!joined) placeWave();
    waveform.update();
    volume.parentElement.hidden = speed.hidden = split.hidden = !joined;
    repeat.setAttribute('aria-pressed', String(timeline.repeat));
    reset.disabled = timeline.begin === 0 && !Number.isFinite(timeline.limit);
    if (joined) progress();
    else clock.textContent = time(duration);
}

function explain() {
    hint.classList.remove('error');
    if (!joined) {
        hint.textContent = 'Чтобы совместить дорожки, перемотайте каждый файл и нажмите «С текущих позиций».';
    } else if (timeline.videoStart || timeline.audioStart) {
        hint.textContent = 'Начальные позиции · видео ' + time(timeline.videoStart, true) +
            ' · звук ' + time(timeline.audioStart, true);
    } else {
        hint.textContent = 'Звук из выбранной дорожки. Отметьте начало и конец фрагмента на шкале.';
    }
}

function report(message) {
    hint.classList.add('error');
    hint.textContent = message;
}

function placeWave() {
    const player = waveSource();
    const state = sources.get(player);
    if (!joined && waveform.box.parentElement !== player.parentElement) {
        if (player === audio) audio.before(waveform.box);
        else video.after(waveform.box);
    }
    waveform.load(state.ready && state.hasAudio ? state.file : null, player.duration);
}

function refresh() {
    const clip = sources.get(video);
    const track = sources.get(audio);
    placeWave();
    reuse.hidden = !clip.ready || !clip.hasAudio || clip.file === track.file;
    if (joined && !(timeline.duration > 0)) return separate();
    transport.hidden = !clip.ready || !track.ready || !(timeline.duration > 0);
    if (!transport.hidden) {
        if (timeline.begin >= timeline.end) timeline.reset();
        explain();
        display();
    } else monitor.update();
}

function pause() {
    revision++;
    cancelAnimationFrame(frame);
    running = false;
    video.pause();
    audio.pause();
    display();
}

function separate() {
    if (!joined) return;
    pause();
    joined = false;
    video.muted = previous.muted;
    video.playbackRate = previous.videoRate;
    audio.playbackRate = previous.audioRate;
    video.loop = previous.videoLoop;
    audio.loop = previous.audioLoop;
    video.controls = audio.controls = true;
    audio.hidden = false;
    timeline = new MediaTimeline(video, audio);
    refresh();
}

function finish() {
    if (!joined || !running) return;
    if (timeline.repeat && !video.paused && !audio.paused) {
        timeline.seek(timeline.begin);
        cancelAnimationFrame(frame);
        frame = requestAnimationFrame(tick);
        return;
    }
    pause();
    timeline.seek(timeline.begin);
    if (timeline.repeat) start();
    else display();
}

let lastDraw = 0;
function tick(now) {
    if (!running) return;
    if (timeline.current >= timeline.end) return finish();
    if (now - lastDraw >= 32) {
        lastDraw = now;
        progress();
    }
    frame = requestAnimationFrame(tick);
}

function showVolume() {
    const off = audio.muted || audio.volume === 0;
    volume.value = off ? 0 : Math.round(audio.volume * 100);
    volume.title = volume.value + '%';
    volume.style.setProperty('--level', volume.title);
    volume.setAttribute('aria-valuetext', volume.title);
    mute.title = off ? 'Включить звук' : 'Выключить звук';
    mute.setAttribute('aria-label', mute.title);
    mute.querySelector('path:last-child').setAttribute('d', off ?
        'm16 9 6 6m0-6-6 6' : 'M16 9a5 5 0 0 1 0 6m3-9a9 9 0 0 1 0 12');
}

async function start(aligned = false, paused = false) {
    if (!joined) {
        if (aligned) {
            if (video.ended || audio.ended || video.currentTime >= video.duration || audio.currentTime >= audio.duration) {
                report('Один из файлов закончился. Перемотайте его назад.');
                return;
            }
            timeline.videoStart = video.currentTime;
            timeline.audioStart = audio.currentTime;
        }
        previous = {muted:video.muted, videoRate:video.playbackRate, audioRate:audio.playbackRate,
            videoLoop:video.loop, audioLoop:audio.loop};
        video.loop = audio.loop = false;
        speed.value = String(previous.videoRate);
        if (!speed.value) speed.value = '1';
        joined = true;
        video.muted = true;
        video.controls = audio.controls = false;
        audio.hidden = true;
        showVolume();
    }
    const token = ++revision;
    const at = timeline.current;
    timeline.seek(at < timeline.begin || at >= timeline.end ? timeline.begin : at);
    video.playbackRate = audio.playbackRate = Number(speed.value);
    running = !paused;
    explain();
    display();
    cancelAnimationFrame(frame);
    if (paused) return;
    frame = requestAnimationFrame(tick);
    try {
        await Promise.all([video.play(), audio.play()]);
    } catch (error) {
        if (revision !== token) return;
        if (error.name === 'NotAllowedError') {
            pause();
            report('Нажмите ▶, чтобы продолжить воспроизведение.');
            return;
        }
        separate();
        report('Не удалось запустить оба файла. Проверьте их по отдельности.');
    }
}

play.addEventListener('click', () => running ? pause() : start());
align.addEventListener('click', () => start(true));
split.addEventListener('click', separate);
speed.addEventListener('change', () => {
    video.playbackRate = audio.playbackRate = Number(speed.value);
});
mute.addEventListener('click', () => {
    if (audio.volume === 0) {
        audio.volume = 0.5;
        audio.muted = false;
    } else {
        audio.muted = !audio.muted;
    }
    showVolume();
});
volume.addEventListener('input', () => {
    audio.volume = Number(volume.value) / 100;
    audio.muted = audio.volume === 0;
    showVolume();
});
function seekTogether(at) {
    if (running && (at < timeline.begin || at >= timeline.end)) pause();
    timeline.seek(at);
    progress();
}
position.addEventListener('input', () => {
    seekTogether(Number(position.value));
    waveform.update();
});
for (const button of [markIn, markOut]) {
    button.addEventListener('click', () => {
        if (!timeline.mark(button === markIn)) {
            report('Конец фрагмента должен быть хотя бы на 0,25 с позже начала.');
            return;
        }
        if (button === markOut) {
            pause();
            timeline.seek(timeline.begin);
        }
        explain();
        display();
    });
}
repeat.addEventListener('click', () => {
    timeline.repeat = !timeline.repeat;
    display();
});
reset.addEventListener('click', () => {
    timeline.reset();
    explain();
    display();
});
for (const player of [video, audio]) {
    player.addEventListener('ended', () => {
        if (joined && player.ended) finish();
    });
    player.addEventListener('pause', () => {
        if (joined && running && player.paused && !player.ended) pause();
    });
}

video.addEventListener('timeupdate', () => {
    if (!joined) return;
    if (running && timeline.current >= timeline.end) return finish();
    if (running) timeline.synchronize();
    progress();
});

function attach(player) {
    const section = player.closest('section');
    const input = section.querySelector('input');
    const remove = section.querySelector('.remove');
    const status = section.querySelector('[role=status]');
    const filename = section.querySelector('.filename');
    const button = section.querySelector('label span');
    const initial = {status: status.textContent, button: button.textContent};
    const state = {file: null, ready: false, load};
    let url = null;
    sources.set(player, state);

    function clear() {
        incoming = null;
        separate();
        player.pause();
        player.loop = false;
        player.removeAttribute('src');
        player.load();
        if (url) URL.revokeObjectURL(url);
        url = null;
        state.file = null;
        state.ready = false;
        input.value = '';
        player.hidden = filename.hidden = remove.hidden = true;
        filename.textContent = '';
        button.textContent = initial.button;
        status.textContent = initial.status;
        status.classList.remove('error');
        refresh();
    }

    function fail(message) {
        incoming = null;
        separate();
        player.pause();
        player.hidden = true;
        state.ready = false;
        status.textContent = message;
        status.classList.add('error');
        refresh();
    }

    function load(file) {
        if (!file) return;
        clear();
        state.file = file;
        const files = new DataTransfer();
        files.items.add(file);
        input.files = files.files;
        url = URL.createObjectURL(file);
        filename.textContent = file.name;
        filename.hidden = remove.hidden = false;
        button.textContent = 'Заменить';
        status.textContent = 'Чтение файла…';
        player.src = url;
    }

    input.addEventListener('change', () => load(input.files[0]));
    remove.addEventListener('click', () => {
        clear();
        input.focus();
    });
    section.addEventListener('dragover', event => {
        if (!event.dataTransfer.types.includes('Files')) return;
        event.preventDefault();
        event.dataTransfer.dropEffect = 'copy';
        section.classList.add('over');
    });
    section.addEventListener('dragleave', event => {
        if (!section.contains(event.relatedTarget)) section.classList.remove('over');
    });
    section.addEventListener('drop', event => {
        event.preventDefault();
        section.classList.remove('over');
        if (event.dataTransfer.files.length === 1) load(event.dataTransfer.files[0]);
        else if (event.dataTransfer.files.length > 1) status.textContent = 'Перетащите один файл за раз.';
    });
    function describe() {
        const size = player.videoWidth ? player.videoWidth + ' × ' + player.videoHeight : '';
        const weight = state.file.size / 1048576;
        status.textContent = [size, time(player.duration), state.hasAudio ? '' : 'Без звука', weight < 1 ? Math.ceil(state.file.size / 1024) + ' КБ' :
            weight.toLocaleString('ru', {maximumFractionDigits: 1}) + ' МБ'].filter(Boolean).join(' · ');
    }

    player.addEventListener('loadedmetadata', () => {
        if (!url || player.currentSrc !== url) return;
        if (player === video && !video.videoWidth) return fail('Выберите файл с видеодорожкой.');
        try {
            state.hasAudio = hasAudioTrack(player) ?? true;
        } catch {
            return fail('Не удалось проверить дорожки файла.');
        }
        if (player === audio && !state.hasAudio) return fail('В файле нет доступной звуковой дорожки.');
        player.hidden = false;
        state.ready = true;
        describe();
        refresh();
        restorePreview();
    });
    player.addEventListener('durationchange', () => {
        if (!state.ready) return;
        describe();
        refresh();
    });
    player.addEventListener('error', () => {
        if (url && player.error) fail('Не удалось открыть файл. Проверьте формат и поддержку кодека в Chromium.');
    });
    window.addEventListener('pagehide', event => { if (!event.persisted) clear(); });
}

attach(video);
attach(audio);

function acceptPreview(preview) {
    if (incoming || sources.get(video).file || sources.get(audio).file) return false;
    const data = structuredClone(preview);
    if (!(data.video || data.audio) || !Number.isFinite(data.position) || data.position < 0 ||
        !Number.isFinite(data.volume) || data.volume < 0 || data.volume > 1 ||
        [data.video, data.audio].some(file => file != null && !(file instanceof File))) return false;
    if (data.video) sources.get(video).load(data.video);
    if (data.audio) sources.get(audio).load(data.audio);
    incoming = data;
    return true;
}

function restorePreview() {
    if (!incoming || document.hidden) return;
    const selected = [video, audio].filter(player => incoming[player.localName]);
    if (selected.some(player => !sources.get(player).ready)) return;
    const snapshot = incoming;
    incoming = null;
    for (const player of selected) {
        player.volume = snapshot.volume;
        player.muted = snapshot.muted;
        player.currentTime = Math.min(snapshot.position, player.duration);
    }
    if (selected.length === 2) {
        timeline.repeat = snapshot.repeat;
        start(false, !snapshot.playing);
    } else {
        const [player] = selected;
        player.loop = snapshot.repeat;
        if (snapshot.playing) {
            const file = sources.get(player).file;
            player.play().catch(() => {
                if (sources.get(player).file === file) {
                    player.closest('section').querySelector('[role=status]').textContent = 'Нажмите ▶, чтобы продолжить.';
                }
            });
        }
    }
}

document.addEventListener('visibilitychange', restorePreview);
reuse.addEventListener('click', () => sources.get(audio).load(sources.get(video).file));
for (const name of ['dragover', 'drop']) {
    document.addEventListener(name, event => event.preventDefault());
}
