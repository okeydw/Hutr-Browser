'use strict';

class Waveform {
    constructor(read, seek) {
        this.read = read;
        this.box = document.querySelector('.waveform');
        this.canvas = this.box.querySelector('canvas');
        this.ctx = this.canvas.getContext('2d');
        this.slider = this.box.querySelector('input');
        this.slider.oninput = () => {
            seek(Number(this.slider.value));
            this.update();
        };
        this.slider.onpointermove = event => {
            this.hover = Math.max(0, Math.min(1, event.offsetX / this.slider.clientWidth));
            this.update();
        };
        this.slider.onpointerleave = () => {
            this.hover = null;
            this.update();
        };
        this.hover = null;
        this.queue = Promise.resolve();
        this.observer = new ResizeObserver(() => this.update());
        this.observer.observe(this.box);
        matchMedia('(prefers-color-scheme: light)').addEventListener('change', () => this.update());
        window.addEventListener('pagehide', event => { if (!event.persisted) this.load(null); });
    }

    load(file, seconds) {
        if (file && this.file === file) return this.update();
        this.file = file;
        this.peaks = null;
        this.shape = null;
        this.hover = null;
        this.box.hidden = true;
        this.ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
        cancelAnimationFrame(this.frame);
        if (!file || file.size > 48 * 1024 * 1024 || (Number.isFinite(seconds) ? seconds > 1800 : file.size > 4 * 1024 * 1024)) return;
        this.queue = this.queue.then(async () => {
            if (this.file !== file) return;
            const bytes = await file.arrayBuffer();
            if (this.file !== file) return;
            const decoder = new OfflineAudioContext(1, 1, 8000);
            const buffer = await decoder.decodeAudioData(bytes);
            if (this.file !== file) return;
            const peaks = new Float32Array(Math.min(buffer.length, 4096));
            let max = 0;
            for (let channel = 0; channel < buffer.numberOfChannels; channel++) {
                const data = buffer.getChannelData(channel);
                for (let i = 0; i < peaks.length; i++) {
                    const end = Math.floor((i + 1) * data.length / peaks.length);
                    const start = Math.floor(i * data.length / peaks.length);
                    let peak = 0, power = 0;
                    for (let j = start; j < end; j++) {
                        peak = Math.max(peak, Math.abs(data[j]));
                        power += data[j] * data[j];
                    }
                    peaks[i] = Math.max(peaks[i], 0.35 * peak + 0.65 * Math.sqrt(power / (end - start)));
                    max = Math.max(max, peaks[i]);
                }
            }
            this.peaks = peaks;
            this.max = Math.max(max, 0.001);
            this.seconds = buffer.duration;
            this.update();
        }).catch(() => { if (this.file === file) this.box.hidden = true; });
    }

    bars(width, height, offset, duration) {
        const saved = this.shape;
        if (saved && saved.width === width && saved.height === height &&
            saved.offset === offset && saved.duration === duration) return saved;
        const columns = Math.max(1, Math.floor(width / 4));
        const step = width / columns;
        const center = Math.round(height * 0.69);
        const index = i => Math.floor((offset + i * duration / columns) * this.peaks.length / this.seconds);
        const top = new Path2D(), bottom = new Path2D();
        for (let i = 0; i < columns; i++) {
            const start = index(i);
            const limit = Math.min(this.peaks.length, Math.max(start + 1, index(i + 1)));
            let peak = 0, power = 0;
            for (let j = start; j < limit; j++) {
                peak = Math.max(peak, this.peaks[j]);
                power += this.peaks[j] ** 2;
            }
            const level = 0.4 * peak + 0.6 * Math.sqrt(power / Math.max(1, limit - start));
            const bar = Math.max(2, Math.round(level / this.max * (center - 3)));
            const x = i * step + 0.5;
            top.roundRect(x, center - bar, step - 1.1, bar, 1);
            bottom.roundRect(x, center + 2, step - 1.1, Math.max(1, bar * 0.39), 1);
        }
        this.shape = {width, height, offset, duration, top, bottom};
        return this.shape;
    }

    update(tick = false) {
        if (!this.peaks) return;
        const {duration, position, offset = 0, begin = 0, end = duration, playing} = this.read();
        this.box.hidden = !(Number.isFinite(duration) && duration > 0);
        if (this.box.hidden) return;
        const width = this.canvas.clientWidth;
        const height = this.canvas.clientHeight;
        if (!width || !height) return;
        const pixel = Math.round(width * position / duration);
        cancelAnimationFrame(this.frame);
        if (playing) this.frame = requestAnimationFrame(() => this.update(true));
        if (tick && pixel === this.pixel) return;
        this.pixel = pixel;
        this.slider.max = duration;
        this.slider.value = position;
        this.slider.setAttribute('aria-valuetext', this.stamp(position) + ' / ' + this.stamp(duration));
        const dpr = devicePixelRatio;
        const ctx = this.ctx;
        if (this.canvas.width !== Math.round(width * dpr) || this.canvas.height !== Math.round(height * dpr)) {
            this.canvas.width = Math.round(width * dpr);
            this.canvas.height = Math.round(height * dpr);
        }
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.clearRect(0, 0, width, height);
        const style = getComputedStyle(this.box);
        const played = style.color;
        const rest = style.getPropertyValue('--muted');
        const {top, bottom} = this.bars(width, height, offset, duration);
        const draw = (left, right, color, alpha) => {
            if (right <= left) return;
            ctx.save();
            ctx.beginPath();
            ctx.rect(width * left / duration, 0, width * (right - left) / duration, height);
            ctx.clip();
            ctx.fillStyle = color;
            ctx.globalAlpha = alpha;
            ctx.fill(top);
            ctx.globalAlpha = alpha * 0.38;
            ctx.fill(bottom);
            ctx.restore();
        };
        draw(0, begin, rest, 0.23);
        draw(end, duration, rest, 0.23);
        const here = Math.min(end, Math.max(begin, position));
        const hover = this.hover === null ? here : Math.min(end, Math.max(begin, duration * this.hover));
        draw(begin, Math.min(here, hover), played, 1);
        draw(Math.min(here, hover), Math.max(here, hover), played, 0.68);
        draw(Math.max(here, hover), end, rest, 0.55);
        ctx.globalAlpha = 1;
        ctx.fillStyle = played;
        for (const point of [begin, end]) {
            if (point > 0 && point < duration) ctx.fillRect(width * point / duration, 0, 2, height);
        }
        ctx.fillStyle = style.getPropertyValue('--ink');
        ctx.fillRect(Math.min(width - 1, width * position / duration), 0, 1.5, height);
        if (this.hover !== null) {
            const x = width * this.hover;
            ctx.fillRect(x, 0, 1, height);
            ctx.font = '600 12px Manrope, sans-serif';
            const text = this.stamp(duration * this.hover);
            const size = ctx.measureText(text).width + 12;
            const left = Math.max(0, Math.min(width - size, x - size / 2));
            ctx.beginPath();
            ctx.roundRect(left, 0, size, 20, 4);
            ctx.fill();
            ctx.fillStyle = style.getPropertyValue('--bg');
            ctx.fillText(text, left + 6, 14);
        }
    }

    stamp(seconds) {
        return Math.floor(seconds / 60) + ':' + String(Math.floor(seconds % 60)).padStart(2, '0');
    }
}
