'use strict';

class HutrMicrophone extends AudioWorkletProcessor {
    constructor() {
        super();
        this.block = new Int16Array(1920);
        this.position = 0;
    }

    process([input]) {
        if (!input.length) return true;
        for (let i = 0; i < input[0].length; i++) {
            let value = 0;
            for (const channel of input) value += channel[i];
            this.block[this.position++] = Math.round(Math.max(-1, Math.min(1, value / input.length)) * 32767);
            if (this.position === this.block.length) {
                this.port.postMessage(this.block.buffer, [this.block.buffer]);
                this.block = new Int16Array(1920);
                this.position = 0;
            }
        }
        return true;
    }
}

registerProcessor('hutr-microphone', HutrMicrophone);
