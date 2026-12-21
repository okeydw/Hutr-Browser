'use strict';

class PlaybackMonitor {
    constructor(video, audio, read) {
        this.video = video;
        this.audio = audio;
        this.read = read;
        this.box = document.getElementById('playback-monitor');
        this.fields = Object.fromEntries([...this.box.querySelectorAll('[id]')].map(e => [e.id, e]));
        this.update = this.update.bind(this);
        this.sample = this.sample.bind(this);
        this.box.addEventListener('toggle', this.update);
        document.addEventListener('visibilitychange', this.update);
        window.addEventListener('pagehide', () => this.stop());
        window.addEventListener('pageshow', this.update);
        for (const player of [video, audio]) {
            for (const event of ['playing', 'pause', 'volumechange', 'seeking', 'seeked', 'ended']) {
                player.addEventListener(event, this.update);
            }
        }
    }

    text(id, text, warn = false) {
        const node = this.fields[id];
        if (node.textContent !== text) node.textContent = text;
        node.classList.toggle('warning', warn);
    }

    disconnect() {
        this.input?.disconnect();
        this.stream?.getTracks().forEach(t => t.stop());
        this.context?.close().catch(() => {});
        this.stream = this.input = this.analyser = this.context = this.source = null;
        this.highest = 0;
        this.level(-60);
    }

    stop() {
        cancelAnimationFrame(this.frame);
        this.frame = null;
        this.baseline = null;
        if (this.source) this.disconnect();
    }

    connect(player) {
        try {
            this.stream = player.captureStream();
            this.stream.getVideoTracks().forEach(track => track.stop());
            this.context = new AudioContext();
            this.input = this.context.createMediaStreamSource(this.stream);
            this.analyser = this.context.createAnalyser();
            this.input.connect(this.analyser);
            this.samples = new Float32Array(this.analyser.fftSize);
            this.source = player;
            this.lastPeak = performance.now();
            this.text('file-peak', 'Измерение…');
        } catch {
            this.disconnect();
            this.text('file-peak', 'Недоступно');
        }
    }

    level(db) {
        const meter = this.fields['file-meter'];
        meter.value = Math.max(-60, Math.min(0, db));
        meter.classList.toggle('hot', db >= -1);
    }

    update() {
        const {clip, track, timeline} = this.read();
        this.box.hidden = !clip.ready && !track.ready;
        if (this.box.hidden || !this.box.open || document.hidden) return this.stop();
        const playing = p => !p.paused && !p.ended;
        const moving = clip.ready && playing(this.video);
        const separate = track.ready && (timeline || playing(this.audio) || !moving);
        const player = separate ? this.audio : this.video;
        const sound = separate ? track : clip;
        this.fields['frame-stats'].hidden = !clip.ready;
        this.fields['sync-stats'].hidden = !timeline;
        this.fields['sound-stats'].hidden = !sound.ready;
        this.text('file-source', separate ? 'Пик аудиодорожки' : 'Пик звука видео');
        const active = sound.ready && sound.hasAudio && playing(player) && !player.muted && player.volume > 0;
        if (!active || this.source !== player) {
            this.disconnect();
            if (active && !player.seeking) this.connect(player);
            else this.text('file-peak', !sound.hasAudio ? 'Нет дорожки' :
                player.muted || !player.volume ? 'Выключен' : player.seeking ? 'Перемотка' : 'Пауза');
        }
        if (!moving) this.baseline = null;
        this.metrics(performance.now());
        cancelAnimationFrame(this.frame);
        this.frame = moving || this.analyser ? requestAnimationFrame(this.sample) : null;
    }

    metrics(now) {
        const {clip, timeline} = this.read();
        this.lastMetrics = now;
        if (clip.ready) {
            const quality = this.video.getVideoPlaybackQuality();
            const shown = quality.totalVideoFrames - quality.droppedVideoFrames;
            this.text('file-drops', 'Пропущено · ' + quality.droppedVideoFrames);
            if (this.video.seeking || this.video.paused || this.video.ended) {
                this.text('file-fps', this.video.seeking ? 'Перемотка' : 'Пауза');
            } else if (!this.baseline || this.baseline.shown > shown) {
                this.baseline = {now, shown};
                this.text('file-fps', 'Измерение…');
            } else if (now - this.baseline.now >= 450) {
                const fps = 1000 * (shown - this.baseline.shown) / (now - this.baseline.now);
                this.text('file-fps', fps.toLocaleString('ru', {maximumFractionDigits:1}) + ' кадр/с', !fps);
                this.baseline = {now, shown};
            }
        }
        if (timeline) {
            const seeking = this.audio.seeking || this.video.seeking;
            const ms = Math.round(timeline.skew * 1000);
            this.text('file-skew', seeking ? '—' : Math.abs(ms) + ' мс', !seeking && Math.abs(ms) > 120);
            this.text('file-leading', seeking ? 'Перемотка' : !ms ? 'Синхронно' : ms > 0 ? 'Звук впереди' : 'Звук отстаёт');
        }
    }

    sample(now) {
        if (now - this.lastMetrics >= 150) this.metrics(now);
        if (this.analyser) {
            this.analyser.getFloatTimeDomainData(this.samples);
            for (const value of this.samples) this.highest = Math.max(this.highest, Math.abs(value));
            if (now - this.lastPeak >= 100) {
                const db = 20 * Math.log10(this.highest);
                const ready = this.context.state === 'running';
                this.level(ready ? db : -60);
                this.text('file-peak', ready ? (db > -60 ? Math.round(db) : '≤ −60') + ' дБFS' : 'Недоступно', ready && db >= -1);
                this.highest = 0;
                this.lastPeak = now;
            }
        }
        this.frame = requestAnimationFrame(this.sample);
    }
}
