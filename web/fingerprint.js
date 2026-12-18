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
}
