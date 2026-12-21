'use strict';

const control = id => document.getElementById(id);
const tabs = Array.from(document.querySelectorAll('[role=tab]'));
for (const tab of tabs) {
    tab.onclick = () => {
        for (const other of tabs) {
            const active = tab === other;
            other.tabIndex = active ? 0 : -1;
            other.setAttribute('aria-selected', String(active));
            control(other.getAttribute('aria-controls')).hidden = !active;
        }
    };
    tab.onkeydown = event => {
        if (!['ArrowLeft','ArrowRight','Home','End'].includes(event.key)) return;
        event.preventDefault();
        const index = tabs.indexOf(tab) + (event.key === 'ArrowLeft' ? -1 : 1);
        const target = event.key === 'Home' ? tabs[0] : event.key === 'End' ? tabs.at(-1) : tabs[(index + tabs.length) % tabs.length];
        target.click();
        target.focus();
    };
}

const play = control('play');
const seek = control('seek');
const repeat = control('repeat');
const volume = control('volume');
const mute = control('mute');
const backward = control('backward');
const forward = control('forward');
const fullPlayer = document.querySelector('.full-player');
const tracks = new Map();
const pending = new Map();
let timeline, playing = false, looping = false, revision = 0, lastVolume = 0.7;
const waveform = new Waveform(() => ({duration:duration(), position:position(), playing}), move);

function stamp(seconds) {
    return Math.floor(seconds/60) + ':' + String(Math.floor(seconds%60)).padStart(2,'0');
}

function position() {
    const source = tracks.get('video') || tracks.get('audio');
    return timeline ? timeline.current : source?.currentTime || 0;
}

function duration() {
    return timeline ? timeline.duration : tracks.values().next().value?.duration;
}

function showTime() {
    const length = duration();
    const finite = Number.isFinite(length) && length > 0;
    seek.disabled = backward.disabled = forward.disabled = !finite;
    seek.max = finite ? length : 1;
    seek.value = finite ? position() : 0;
    seek.style.setProperty('--level', 100 * Number(seek.value) / Number(seek.max) + '%');
    seek.setAttribute('aria-valuetext', stamp(Number(seek.value)));
    control('elapsed').textContent = stamp(position());
    control('duration').textContent = finite ? stamp(length) : tracks.size ? '–:––' : '0:00';
}

function syncPlayer() {
    const video = tracks.get('video');
    const audio = tracks.get('audio');
    play.disabled = repeat.disabled = !tracks.size;
    play.querySelector('path').setAttribute('d', playing ? 'M6 5h4v14H6zm8 0h4v14h-4z' : 'M7 4v16l13-8Z');
    play.setAttribute('aria-label', playing ? 'Пауза' : 'Воспроизвести');
    play.title = play.getAttribute('aria-label');
    control('screen').classList.toggle('playing', playing);
    control('cover').hidden = Boolean(video);
    const name = control('file-name');
    name.textContent = video?.title || audio?.title || 'Выберите файл';
    name.title = tracks.size ? name.textContent : '';
    repeat.setAttribute('aria-pressed', String(looping));
    const off = Number(volume.value) === 0;
    mute.setAttribute('aria-label', off ? 'Включить звук' : 'Выключить звук');
    mute.setAttribute('aria-pressed', String(off));
    mute.title = mute.getAttribute('aria-label');
    volume.title = Math.round(Number(volume.value) * 100) + '%';
    volume.style.setProperty('--level', volume.title);
    volume.setAttribute('aria-valuetext', volume.title);
    mute.querySelector('path:last-child').setAttribute('d', off ? 'm16 9 6 6m0-6-6 6' :
        'M15 8a6 6 0 0 1 0 8m3-11a10 10 0 0 1 0 14');
    for (const [kind, track] of tracks) {
        track.muted = off || Boolean(timeline && kind === 'video');
        track.volume = Number(volume.value);
        track.loop = !timeline && looping;
    }
    const source = timeline ? 'Звук · ' + audio.title : audio ? 'Аудио' :
        video?.silent ? 'Без звука' : 'Видео';
    const status = control('playback-state');
    status.textContent = pending.size ? 'Проверяем файл…' :
        tracks.size ? source + (timeline ? '' : playing ? ' · Играет' : ' · Пауза') : 'Видео или звук';
    status.title = status.textContent;
    fullPlayer.title = tracks.size ? 'Продолжить в полном плеере после закрытия меню' : 'Открыть полный плеер';
    fullPlayer.setAttribute('aria-label', fullPlayer.title);
    showTime();
    waveform.update();
}

function pause() {
    revision++;
    playing = false;
    for (const track of tracks.values()) track.pause();
    syncPlayer();
}

function move(at) {
    if (!Number.isFinite(duration()) || !Number.isFinite(at)) return;
    at = Math.max(0, Math.min(at, duration()));
    if (timeline) timeline.seek(at);
    else for (const track of tracks.values()) track.currentTime = at;
    showTime();
    waveform.update();
}

async function start() {
    if (!tracks.size) return;
    if (position() >= duration()) move(0);
    const token = ++revision;
    playing = true;
    syncPlayer();
    try {
        await Promise.all([...tracks.values()].map(track => track.play()));
    } catch (error) {
        if (revision !== token) return;
        pause();
        showError(error.name === 'NotAllowedError' ? 'Нажмите кнопку воспроизведения.' :
            'Не удалось воспроизвести файл. Проверьте формат и кодек.');
    }
}

function release(track) {
    if (!track) return;
    track.onloadedmetadata = track.onerror = track.ontimeupdate = track.onended = track.ondurationchange = null;
    track.pause();
    URL.revokeObjectURL(track.src);
    track.removeAttribute('src');
    track.load();
}

function change(kind, next) {
    const resume = playing;
    const at = position();
    pause();
    const old = tracks.get(kind);
    const slot = control(kind + '-player');
    const button = document.querySelector('[data-file="' + kind + '"]');
    const label = kind === 'video' ? 'Видео' : 'Звук';
    button.title = next ? label + ' · ' + next.title + ' · Заменить' : 'Выбрать ' + label.toLowerCase();
    button.setAttribute('aria-label', button.title);
    control('remove-' + kind).hidden = !next;
    tracks.delete(kind);
    release(old);
    if (next) {
        next.id = slot.id;
        next.hidden = kind === 'audio';
        slot.replaceWith(next);
        tracks.set(kind, next);
        next.ondurationchange = () => { showTime(); waveform.update(); };
        next.ontimeupdate = () => {
            if (playing && timeline && kind === 'video' && !next.ended) timeline.synchronize();
            showTime();
        };
        next.onended = () => {
            if (!playing || !next.ended) return;
            pause();
            move(0);
            if (looping) start();
        };
        next.onerror = () => {
            if (!next.error) return;
            pause();
            change(kind, null);
            showError(label + ' · Ошибка декодирования файла.');
        };
    } else slot.hidden = true;
    timeline = tracks.size === 2 ? new MediaTimeline(tracks.get('video'), tracks.get('audio')) : null;
    const sound = tracks.get('audio') || tracks.get('video');
    waveform.load(sound?.silent ? null : sound?.file, sound?.duration);
    if (!tracks.size) looping = false;
    if (next) move(0);
    else if (tracks.size) move(at);
    syncPlayer();
    if (next || resume) start();
}

function cancel(kind) {
    release(pending.get(kind));
    pending.delete(kind);
    control('error').hidden = true;
}

function select(kind, file, libraryId) {
    cancel(kind);
    const candidate = document.createElement(kind);
    pending.set(kind, candidate);
    candidate.playsInline = true;
    candidate.preload = 'metadata';
    candidate.title = file.name;
    candidate.file = file;
    candidate.libraryId = libraryId;
    function fail(message) {
        cancel(kind);
        syncPlayer();
        showError(message);
    }
    candidate.onerror = () => fail('Не удалось открыть файл. Проверьте формат и кодек.');
    candidate.onloadedmetadata = () => {
        if (kind === 'video' && !candidate.videoWidth) return fail('В файле нет видеодорожки.');
        try {
            candidate.silent = hasAudioTrack(candidate) === false;
        } catch {
            return fail('Не удалось проверить дорожки файла.');
        }
        if (kind === 'audio' && candidate.silent) return fail('В файле нет доступной звуковой дорожки.');
        candidate.onloadedmetadata = null;
        pending.delete(kind);
        if (!libraryId) candidate.libraryId = mediaLibrary.save(file, kind, candidate.duration);
        change(kind, candidate);
    };
    candidate.src = URL.createObjectURL(file);
    syncPlayer();
}

mediaLibrary.connect(select, id => {
    for (const kind of ['video', 'audio']) {
        if (pending.get(kind)?.libraryId === id) cancel(kind);
        if (tracks.get(kind)?.libraryId === id) change(kind, null);
    }
    syncPlayer();
});

for (const button of document.querySelectorAll('[data-file]')) {
    const kind = button.dataset.file;
    const input = control(kind + '-file');
    button.onclick = () => input.click();
    input.onchange = () => {
        const file = input.files[0];
        input.value = '';
        if (file) select(kind, file);
    };
    control('remove-' + kind).onclick = () => {
        cancel(kind);
        change(kind, null);
        button.focus();
    };
}
play.onclick = () => playing ? pause() : start();
volume.oninput = () => {
    if (Number(volume.value)) lastVolume = Number(volume.value);
    syncPlayer();
};
mute.onclick = () => {
    volume.value = Number(volume.value) ? 0 : lastVolume;
    syncPlayer();
};
seek.oninput = () => move(Number(seek.value));
backward.onclick = () => move(position() - 5);
forward.onclick = () => move(position() + 5);
repeat.onclick = () => { looping = !looping; syncPlayer(); };
function clearPreview() {
    pause();
    for (const kind of ['video','audio']) {
        cancel(kind);
        change(kind, null);
    }
}

async function transferPreview(url, contexts) {
    if (pending.size) {
        showError('Дождитесь проверки файла и нажмите ещё раз.');
        return true;
    }
    if (!tracks.size) return false;
    const pane = control('player-pane');
    pane.inert = true;
    const receiver = id => chrome.extension.getViews({type:'tab', tabId:id})
        .find(view => view.location.href === url && typeof view.acceptPreview === 'function');
    function offer(view) {
        return view.acceptPreview({
            video:tracks.get('video')?.file, audio:tracks.get('audio')?.file,
            position:position(), volume:lastVolume, muted:Number(volume.value) === 0,
            repeat:looping, playing
        });
    }
    try {
        let target;
        for (const tab of contexts) {
            if (tab.frameId !== 0 || tab.tabId < 0) continue;
            const view = receiver(tab.tabId);
            if (view && offer(view)) {
                target = {id:tab.tabId, windowId:tab.windowId};
                break;
            }
        }
        if (!target) {
            target = await chrome.tabs.create({url, active:false});
            const deadline = performance.now() + 5000;
            let view;
            while (!(view = receiver(target.id)) && performance.now() < deadline) {
                await new Promise(resolve => setTimeout(resolve, 40));
            }
            if (!view || !offer(view)) {
                showError('Не удалось передать дорожки. Файлы остались в меню.');
                return true;
            }
        }
        pause();
        await chrome.tabs.update(target.id, {active:true});
        clearPreview();
        await chrome.windows.update(target.windowId, {focused:true});
        return true;
    } finally {
        pane.inert = false;
    }
}

window.addEventListener('pagehide', clearPreview);
syncPlayer();
