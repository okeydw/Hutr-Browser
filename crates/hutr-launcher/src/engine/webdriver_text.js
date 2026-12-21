function renderedText(root) {
  const lines = [''];
  const trim = value => value.replace(/^[^\S\u00a0]+|[^\S\u00a0]+$/gu, '');
  const blockBreak = () => {
    if (trim(lines.at(-1))) lines.push('');
  };
  const hidden = (element, style) => {
    if (style.display === 'none' || style.opacity === '0') return true;
    if (style.display === 'contents') return false;
    if (style.overflowX === 'hidden' || style.overflowY === 'hidden') {
      const rect = element.getBoundingClientRect();
      return rect.width === 0 || rect.height === 0;
    }
    return false;
  };
  const parent = element => element.assignedSlot || element.parentElement || element.getRootNode().host;
  for (let ancestor = parent(root); ancestor; ancestor = parent(ancestor)) {
    if (hidden(ancestor, getComputedStyle(ancestor))) return '';
  }

  function append(text, style) {
    if (style.visibility !== 'visible') return;
    let value = text.replace(/[\u200b\u200e\u200f]/g, '').replace(/\r\n?/g, '\n');
    const space = style.whiteSpace;
    if (space === 'normal' || space === 'nowrap') value = value.replace(/\n/g, ' ');
    if (space === 'pre' || space === 'pre-wrap' || space === 'break-spaces') {
      value = value.replace(/[ \t\f\v\u2028\u2029]/g, '\u00a0');
    } else {
      value = value.replace(/[ \t\f\v\u2028\u2029]+/g, ' ');
    }
    switch (style.textTransform) {
      case 'uppercase': value = value.toUpperCase(); break;
      case 'lowercase': value = value.toLowerCase(); break;
      case 'capitalize': value = value.replace(/(^|[^\p{L}\p{N}])\p{L}/gu, part => part.toUpperCase()); break;
    }
    if (lines.at(-1).endsWith(' ') && value.startsWith(' ')) value = value.slice(1);
    lines[lines.length - 1] += value;
  }

  function children(nodes, style, skipAssigned = false) {
    for (const child of nodes) {
      if (skipAssigned && child.assignedSlot) continue;
      if (child.nodeType === Node.TEXT_NODE) append(child.data, style);
      else if (child.nodeType === Node.ELEMENT_NODE) visit(child);
    }
  }

  function visit(element) {
    const style = getComputedStyle(element);
    if (hidden(element, style)) return;
    if (element.localName === 'br') {
      lines.push('');
      return;
    }
    if (element instanceof HTMLSlotElement) {
      const assigned = element.assignedNodes();
      children(assigned.length ? assigned : element.childNodes, style);
      return;
    }
    const display = style.display;
    const cell = display === 'table-cell';
    const block = !cell && !display.startsWith('inline') && display !== 'ruby';
    if (block) blockBreak();
    if (element.shadowRoot) {
      children(element.shadowRoot.childNodes, style);
      if (block) blockBreak();
    }
    children(element.childNodes, style, !!element.shadowRoot);
    if (cell && lines.at(-1) && !lines.at(-1).endsWith(' ')) lines[lines.length - 1] += ' ';
    if (block) blockBreak();
  }

  visit(root);
  return trim(lines.map(trim).join('\n')).replace(/\u00a0/g, ' ');
}
