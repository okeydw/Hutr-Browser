function packScriptResult(value) {
    const nodes = [];
    const paths = [];
    const windows = [];
    const windowIndex = new Map();
    const windowPaths = [];
    const ancestors = new Set();
    function clone(item, path) {
        if (item == null) return null;
        if (typeof item === 'bigint') throw new TypeError('BigInt cannot be returned as JSON');
        if (typeof item !== 'object' && typeof item !== 'function') return item;
        if (item === globalThis || (Object.prototype.toString.call(item) === '[object Window]' && item.window === item)) {
            if (item.closed) throw new TypeError('Closed browsing context');
            if (!windowIndex.has(item)) {
                windowIndex.set(item, windows.length);
                windows.push(item);
                windowPaths.push([]);
            }
            windowPaths[windowIndex.get(item)].push(path);
            return null;
        }
        let nodeType;
        if ('nodeType' in item) {
            try {
                nodeType = Object.getOwnPropertyDescriptor(Node.prototype, 'nodeType').get.call(item);
            } catch (error) {
                if (!(error instanceof TypeError)) throw error;
            }
        }
        if (nodeType === 1 || (nodeType === 11 && item.host)) {
            nodes.push(item);
            paths.push(path);
            return null;
        }
        if (ancestors.has(item)) throw new TypeError('Cyclic script result');
        ancestors.add(item);
        let copy;
        if (typeof item.toJSON === 'function') {
            copy = clone(item.toJSON(), path);
        } else if (Array.isArray(item) || ['[object NodeList]', '[object HTMLCollection]', '[object Arguments]'].includes(Object.prototype.toString.call(item))) {
            copy = Array.from(item, (child, index) => clone(child, path + '/' + index));
        } else {
            copy = Object.create(null);
            for (const key of Object.keys(item)) {
                const token = key.replaceAll('~', '~0').replaceAll('/', '~1');
                copy[key] = clone(item[key], path + '/' + token);
            }
        }
        ancestors.delete(item);
        return copy;
    }
    return {value: clone(value, ''), paths, nodes, windowPaths, windows};
}
