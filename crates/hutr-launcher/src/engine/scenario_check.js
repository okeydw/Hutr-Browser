(find, condition, expected) => {
    if (document.readyState === "loading") return false;
    let node;
    try {
        node = find();
    } catch (error) {
        if (error.name === "SyntaxError") return "invalid_selector";
        throw error;
    }
    if (condition === "missing") return !node;
    if (!node) return false;
    const visible = () => node.checkVisibility({opacityProperty: true, visibilityProperty: true}) &&
        Array.from(node.getClientRects()).some(rect => rect.width > 0 && rect.height > 0);
    const normalize = value => value.trim().replace(/\s+/gu, " ");
    switch (condition) {
        case "visible": return visible();
        case "hidden": return !visible();
        case "enabled": return node.matches(":enabled");
        case "disabled": return node.matches(":disabled");
        case "checked":
        case "unchecked":
            return node.matches('input[type="checkbox"], input[type="radio"]') && !node.indeterminate &&
                node.checked === (condition === "checked");
        case "text_equals":
        case "text_contains": {
            if (!visible()) return false;
            const text = normalize(node.innerText ?? node.textContent ?? "");
            const target = normalize(expected);
            return condition === "text_equals" ? text === target : text.includes(target);
        }
        default: throw new Error("Unknown condition");
    }
}
