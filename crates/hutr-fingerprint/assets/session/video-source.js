'use strict';

class VideoSource {
    constructor() {
        this.track = new MediaStreamTrackGenerator({kind:'video'});
        this.writer = this.track.writable.getWriter();
        this.epoch = 0;
        this.blank = new OffscreenCanvas(640, 360);
        this.blank.getContext('2d', {alpha:false}).fillRect(0, 0, 640, 360);
        this.clear();
    }

    async send(image) {
        this.device?.frame(image);
        if (this.closed || !this.writer.desiredSize) return;
        const frame = new VideoFrame(image, {timestamp:Math.round(performance.now() * 1000)});
        try {
            await this.writer.write(frame);
        } finally {
            frame.close();
        }
    }

    clear() {
        this.epoch++;
        this.reader?.cancel().catch(() => {});
        this.reader = null;
        this.input?.stop();
        this.input = null;
        if (!this.closed) this.send(this.blank).catch(() => {});
    }

    async use(track) {
        this.clear();
        const epoch = this.epoch;
        this.input = track;
        const reader = new MediaStreamTrackProcessor({track, maxBufferSize:1}).readable.getReader();
        this.reader = reader;
        try {
            while (this.epoch === epoch) {
                const {done, value} = await reader.read();
                if (done) break;
                try {
                    if (this.epoch === epoch) await this.send(value);
                } finally {
                    value.close();
                }
            }
        } finally {
            reader.releaseLock();
            if (this.epoch === epoch) this.clear();
        }
    }

    close() {
        this.closed = true;
        this.clear();
        this.writer.close().catch(() => {});
        this.track.stop();
    }
}
