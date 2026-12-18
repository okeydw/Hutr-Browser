'use strict';

class DeviceOutput {
    constructor() {
        this.canvas = new OffscreenCanvas(640, 360);
        this.draw = this.canvas.getContext('2d', {alpha:false, willReadFrequently:true});
        this.abort = new AbortController();
        this.lastFrame = -Infinity;
        this.queue = Promise.resolve();
        this.waiting = 0;
    }

    async open(context, source) {
        const response = await fetch('media.json', {cache:'no-store'});
        const {port, token} = await response.json();
        if (!Number.isInteger(port) || port < 22000 || port >= 30000 || !/^[0-9a-f]{64}$/.test(token)) {
            throw new Error('Invalid Hutr media configuration');
        }
        await context.audioWorklet.addModule('microphone-worklet.js');
        if (this.abort.signal.aborted) return;
        this.base = 'http://127.0.0.1:' + port;
        this.headers = {authorization:'Bearer ' + token};
        this.node = new AudioWorkletNode(context, 'hutr-microphone', {numberOfOutputs:0});
        this.node.port.onmessage = event => {
            if (this.waiting >= 3 || this.abort.signal.aborted) return;
            this.waiting++;
            this.queue = this.queue.then(() => this.post('audio', event.data)).finally(() => this.waiting--);
        };
        source.connect(this.node);
    }

    async post(path, body) {
        try {
            const response = await fetch(this.base + '/' + path, {
                method:'POST', headers:this.headers, body, credentials:'omit', redirect:'error',
                signal:AbortSignal.any([this.abort.signal, AbortSignal.timeout(1200)])
            });
            this[path + 'Error'] = !response.ok;
        } catch { this[path + 'Error'] = true; }
    }

    frame(image) {
        const now = performance.now();
        if (!this.base || this.busy || now - this.lastFrame < 32 || this.abort.signal.aborted) return;
        this.lastFrame = now;
        const w = image.displayWidth || image.width, h = image.displayHeight || image.height;
        const ratio = Math.min(640 / w, 360 / h);
        this.draw.fillRect(0, 0, 640, 360);
        this.draw.drawImage(image, (640 - w * ratio) / 2, (360 - h * ratio) / 2, w * ratio, h * ratio);
        this.busy = true;
        this.post('video', this.draw.getImageData(0, 0, 640, 360).data).finally(() => this.busy = false);
    }

    close() {
        this.abort.abort();
        this.node?.port.close();
        if (this.base) fetch(this.base + '/stop', {
            method:'POST', headers:this.headers, credentials:'omit', redirect:'error', keepalive:true
        }).catch(() => {});
    }
}
