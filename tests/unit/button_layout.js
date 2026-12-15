(() => {
    const errors = [];
    function inspect(button) {
        const box = button.getBoundingClientRect();
        if (!box.width || !box.height) return;
        const name = button.id || button.textContent.trim();
        if (button.scrollWidth > button.clientWidth + 1 || button.scrollHeight > button.clientHeight + 1 ||
            box.left < -1 || box.right > document.documentElement.clientWidth + 1) errors.push([name, 'container']);
        const tree = document.createTreeWalker(button, NodeFilter.SHOW_TEXT);
        const range = document.createRange();
        while (tree.nextNode()) {
            const node = tree.currentNode;
            if (!node.textContent.trim()) continue;
            range.selectNodeContents(node);
            for (const rect of range.getClientRects()) {
                if (rect.left < box.left - 1 || rect.top < box.top - 1 ||
                    rect.right > box.right + 1 || rect.bottom > box.bottom + 1) {
                    errors.push([name, node.textContent, rect.toJSON(), box.toJSON()]);
                }
            }
            for (const word of node.data.matchAll(/[\p{L}\p{N}]+/gu)) {
                range.setStart(node, word.index);
                range.setEnd(node, word.index + word[0].length);
                const lines = new Set([...range.getClientRects()].map(rect => Math.round(rect.top)));
                if (lines.size > 1) errors.push([name, 'split word', word[0]]);
            }
        }
    }
    document.querySelectorAll('button, label:has(input[type=file]), a.diagnose, .full-player, #playback-monitor summary, .readings > div').forEach(inspect);
    const marks = [...document.querySelectorAll('.marks:not([hidden]) button span')];
    const previous = marks.map(span => span.textContent);
    for (const span of marks) span.textContent = '1234:56,78';
    for (const span of marks) inspect(span.closest('button'));
    marks.forEach((span, i) => span.textContent = previous[i]);
    return errors;
})()
