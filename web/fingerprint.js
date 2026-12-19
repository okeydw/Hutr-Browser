function mixHash(a, b, c) {
    let h = (c ^ Math.imul(a | 0, 0x9e3779b1)) >>> 0;
    h = (h ^ Math.imul(b | 0, 0x85ebca6b)) >>> 0;
    h = (h ^ Math.imul(c | 0, 0xc2b2ae35)) >>> 0;
    h ^= h >>> 16;
    h = Math.imul(h, 0x7feb352d) >>> 0;
    h ^= h >>> 15;
    h = Math.imul(h, 0x846ca68b) >>> 0;
    h ^= h >>> 16;
    return h >>> 0;
}

function (config) {
    if (!/^https?:/.test(globalThis.origin)) return;
    if (Object.hasOwn(globalThis, 'hutr_emulation_config')) return;
    Object.defineProperty(globalThis, 'hutr_emulation_config', { value: config, configurable: true });

    for (const [name, value] of Object.entries({
        userAgent: config.userAgent,
        platform: config.platform,
        hardwareConcurrency: config.hardwareConcurrency,
        deviceMemory: config.deviceMemory,
    })) {
        if (value != null) Object.defineProperty(navigator, name, { get: () => value, configurable: true });
    }

    if (config.gpuVendor != null || config.gpuRenderer != null) {
        for (const context of [globalThis.WebGLRenderingContext, globalThis.WebGL2RenderingContext]) {
            if (!context) continue;
            const getParameter = context.prototype.getParameter;
            context.prototype.getParameter = function (param) {
                const value = getParameter.apply(this, arguments);
                if (typeof value !== 'string') return value;
                if (param === 0x9245) return config.gpuVendor ?? value;
                if (param === 0x9246) return config.gpuRenderer ?? value;
                return value;
            };
        }
    }

    if (config.disableWebgpu) {
        Reflect.deleteProperty(Object.getPrototypeOf(navigator), 'gpu');
        Reflect.deleteProperty(globalThis, 'GPUAdapter');
    }

    if (config.canvasNoise) {
        const ctxProto = CanvasRenderingContext2D.prototype;
        const origGetImageData = ctxProto.getImageData;
        const origToDataURL = HTMLCanvasElement.prototype.toDataURL;

        function perturb(imgData, sx, sy) {
            if (!imgData?.data) return imgData;
            const d = imgData.data, w = imgData.width, h = imgData.height;
            for (let y = 0; y < h; y++) {
                for (let x = 0; x < w; x++) {
                    const idx = (y * w + x) * 4;
                    if (d[idx + 3] === 0) continue;
                    const hv = mixHash(sx + x, sy + y, config.noiseSeed || 1);
                    if ((hv & 3) === 0) {
                        const ch = hv % 3;
                        d[idx + ch] = d[idx + ch] < 128 ? d[idx + ch] + 1 : d[idx + ch] - 1;
                    }
                }
            }
            return imgData;
        }

        ctxProto.getImageData = function(sx, sy, sw, sh) {
            return perturb(origGetImageData.apply(this, arguments), sx, sy);
        };

        HTMLCanvasElement.prototype.toDataURL = function(type, quality) {
            const clone = this.cloneNode();
            const ctx = clone.getContext('2d');
            ctx.drawImage(this, 0, 0);
            const img = ctx.getImageData(0, 0, clone.width, clone.height);
            perturb(img, 0, 0);
            ctx.putImageData(img, 0, 0);
            return origToDataURL.call(clone, type, quality);
        };
    }

    if (config.audioNoise) {
        const origGetChannelData = AudioBuffer.prototype.getChannelData;
        const origGetFloatFrequencyData = AnalyserNode.prototype.getFloatFrequencyData;

        AudioBuffer.prototype.getChannelData = function(channel) {
            const arr = origGetChannelData.apply(this, arguments);
            if (!arr?.length) return arr;
            const ch = channel | 0;
            for (let i = 0; i < arr.length; i++) {
                const hv = mixHash(ch, i, config.noiseSeed || 7);
                const sign = (hv & 1) ? 1 : -1;
                const delta = sign * (1e-7 + ((hv >>> 1) & 0xff) * 1e-9);
                arr[i] += delta;
            }
            return arr;
        };

        AnalyserNode.prototype.getFloatFrequencyData = function(array) {
            origGetFloatFrequencyData.apply(this, arguments);
            if (array?.length) {
                for (let i = 0; i < array.length; i++) {
                    const hv = mixHash(array.length, i, config.noiseSeed || 13);
                    const sign = (hv & 1) ? 1 : -1;
                    array[i] += sign * (1e-7 + ((hv >>> 1) & 0xff) * 1e-9);
                }
            }
        };
    }

    if (config.webrtcMode === 'disabled') {
        const blockRtc = function() {
            throw new DOMException('WebRTC is disabled', 'NotAllowedError');
        };
        Object.defineProperty(globalThis, 'RTCPeerConnection', { value: blockRtc, configurable: true });
        Object.defineProperty(globalThis, 'webkitRTCPeerConnection', { value: blockRtc, configurable: true });
        if (navigator.mediaDevices) {
            navigator.mediaDevices.enumerateDevices = () => Promise.resolve([]);
        }
    } else if (config.webrtcMode === 'proxy_only') {
        const wrapDesc = (desc) => {
            if (!desc || !desc.sdp) return desc;
            desc.sdp = desc.sdp.split('\n').filter(line => !line.startsWith('a=candidate:') || line.indexOf('typ host') === -1).join('\n');
            return desc;
        };
        ['RTCPeerConnection', 'webkitRTCPeerConnection'].forEach(name => {
            if (typeof globalThis[name] !== 'function') return;
            const Orig = globalThis[name];
            const proto = Orig.prototype;
            ['createOffer', 'createAnswer'].forEach(m => {
                if (typeof proto[m] === 'function') {
                    const origM = proto[m];
                    proto[m] = function() { return origM.apply(this, arguments).then(wrapDesc); };
                }
            });
        });
    }
}
