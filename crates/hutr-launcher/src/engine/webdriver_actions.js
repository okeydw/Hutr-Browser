function requireViewport(view) {
    const viewport = view.visualViewport;
    if (viewport && (viewport.scale !== 1 || viewport.offsetLeft || viewport.offsetTop)) {
        fail("unsupported operation", "Операция при увеличенном визуальном viewport не поддерживается");
    }
}

function frameProjection(view) {
    let frame;
    try { frame = view.frameElement; } catch {}
    if (!frame) fail("unsupported operation", "Родительский фрейм недоступен");
    const parentView = frame.ownerDocument.defaultView;
    const unsupported = () => fail("unsupported operation", "Не поддерживаются 3D-преобразования и траектории движения iframe");
    const axes = new DOMMatrix();
    for (let el = frame; el; el = el.assignedSlot || el.parentElement || el.getRootNode().host) {
        const style = parentView.getComputedStyle(el);
        if (style.display === "contents" || (style.display === "inline" && el !== frame)) continue;
        if (style.perspective !== "none" || style.offsetPath !== "none") unsupported();
        if (style.transform !== "none") {
            const matrix = new DOMMatrix(style.transform);
            if (!matrix.is2D) unsupported();
            axes.preMultiplySelf(matrix);
        }
        if (style.scale !== "none") {
            const [sx, sy = sx, sz = 1] = style.scale.split(" ").map(Number);
            if (sz !== 1) unsupported();
            axes.preMultiplySelf(new DOMMatrix().scaleSelf(sx, sy));
        }
        if (style.rotate !== "none") {
            const angle = style.rotate.match(/^(?:z )?(-?[\d.e+-]+)deg$/);
            if (!angle) unsupported();
            axes.preMultiplySelf(new DOMMatrix().rotateSelf(Number(angle[1])));
        }
    }
    const outer = frame.getBoundingClientRect();
    const style = parentView.getComputedStyle(frame);
    const inset = side => parseFloat(style["border" + side + "Width"]) + parseFloat(style["padding" + side]);
    const left = inset("Left"), top = inset("Top");
    const borderBox = style.boxSizing === "border-box";
    const w = parseFloat(style.width) + (borderBox ? 0 : left + inset("Right"));
    const h = parseFloat(style.height) + (borderBox ? 0 : top + inset("Bottom"));
    const {a, b, c, d} = axes;
    const sx = outer.width / (Math.abs(a * w) + Math.abs(c * h));
    const sy = outer.height / (Math.abs(b * w) + Math.abs(d * h));
    if (!Number.isFinite(sx * sy) || sx <= 0 || sy <= 0 || Math.abs(a * d - b * c) < 1e-10) {
        fail("element not interactable", "У фрейма нет видимой области");
    }
    const project = ([x, y]) => {
        const u = x + left - w / 2, v = y + top - h / 2;
        return [outer.left + outer.width / 2 + (a * u + c * v) * sx,
                outer.top + outer.height / 2 + (b * u + d * v) * sy];
    };
    return {frame, parentView, project};
}

function clipViewport(points, view) {
    for (const [axis, edge, sign] of [[0, 0, 1], [1, 0, 1], [0, view.innerWidth, -1], [1, view.innerHeight, -1]]) {
        if (!points.length) break;
        const clipped = [];
        let previous = points.at(-1);
        for (const point of points) {
            const inside = (point[axis] - edge) * sign >= 0;
            if (inside !== ((previous[axis] - edge) * sign >= 0)) {
                const f = (edge - previous[axis]) / (point[axis] - previous[axis]);
                clipped.push(previous.map((val, i) => val + (point[i] - val) * f));
            }
            if (inside) clipped.push(point);
            previous = point;
        }
        points = clipped;
    }
    return points;
}

function screenshotClip(node) {
    node.scrollIntoView({block: "nearest", inline: "nearest", behavior: "instant"});
    requireLive(node, false);
    const {left, top, right, bottom} = node.getBoundingClientRect();
    let points = [[left, top], [right, top], [right, bottom], [left, bottom]];
    let view = node.ownerDocument.defaultView;
    for (;;) {
        requireViewport(view);
        points = clipViewport(points, view);
        const area = points.reduce((sum, [x, y], i) => {
            const [nx, ny] = points[(i + 1) % points.length];
            return sum + x * ny - nx * y;
        }, 0);
        if (Math.abs(area) < 1e-8) {
            fail("unable to capture screen", "У элемента нет видимой области для снимка");
        }
        if (view === view.top) break;
        const {parentView, project} = frameProjection(view);
        points = points.map(project);
        view = parentView;
    }
    const xs = points.map(([x]) => x + view.scrollX);
    const ys = points.map(([, y]) => y + view.scrollY);
    const ratio = view.devicePixelRatio || 1;
    const aligned = points.every(([x, y], i) => {
        const [nx, ny] = points[(i + 1) % points.length];
        return Math.abs(x - nx) < 1e-7 || Math.abs(y - ny) < 1e-7;
    });
    const low = values => (aligned ? Math.round : Math.floor)(Math.min(...values) * ratio + 1e-7) / ratio;
    const high = values => (aligned ? Math.round : Math.ceil)(Math.max(...values) * ratio + 1e-7) / ratio;
    const x = low(xs), y = low(ys);
    const width = Math.max(1 / ratio, high(xs) - x);
    const height = Math.max(1 / ratio, high(ys) - y);
    return {x, y, width, height, scale: 1};
}

function actionPoint(node, {x, y, relative}) {
    let view = window;
    if (node) {
        node.scrollIntoView({block: "nearest", inline: "nearest", behavior: "instant"});
        requireLive(node, false);
        const rect = node.getClientRects()[0];
        if (!rect || !rect.width || !rect.height) fail("element not interactable", "Нет области для наведения");
        x += Math.floor((Math.max(0, rect.left) + Math.min(view.innerWidth, rect.right)) / 2);
        y += Math.floor((Math.max(0, rect.top) + Math.min(view.innerHeight, rect.bottom)) / 2);
    }
    if (relative) view = view.top;
    for (;;) {
        requireViewport(view);
        if (!Number.isFinite(x + y) || x < 0 || y < 0 || x >= view.innerWidth || y >= view.innerHeight) {
            fail("move target out of bounds", "Координаты за пределами окна");
        }
        if (view === view.top) return {x, y};
        const {parentView, project} = frameProjection(view);
        [x, y] = project([x, y]);
        view = parentView;
    }
}

function webdriverAction(node, args) {
    const error = (code, message) => ({error: code, message});
    const stale = () => error("stale element reference", "Элемент удалён из документа");
    const done = {value: null};
    if (!node || !node.isConnected) return stale();
    const doc = node.ownerDocument;
    const win = doc.defaultView;
    if (!win || win.document !== doc) return stale();
    const option = node.localName === "option";
    const target = option ? node.closest("select") : node;
    if (!target) return error("element not interactable", "У элемента option отсутствует select");
    const input = node.localName === "input";
    const textarea = node.localName === "textarea";
    const file = input && node.type === "file";
    const textTypes = ["text", "search", "tel", "url", "email", "password", "date", "month", "week",
                       "time", "datetime-local", "number", "range", "color", "file"];
    const content = node.isContentEditable && !input && !textarea;
    const editable = textarea || (input && textTypes.includes(node.type)) || content;
    const disabled = () => node.matches(":disabled") || target.matches(":disabled");
    const readonly = () => (input || textarea) && node.readOnly;
    const parent = el => el.assignedSlot || el.parentElement || el.getRootNode().host;

    function checkPoint(element, x, y) {
        const roots = new Map();
        for (let ancestor = element; ancestor; ancestor = parent(ancestor)) {
            const root = ancestor.getRootNode();
            if (root.host) roots.set(root.host, root);
        }
        let hit = element.ownerDocument.elementFromPoint(x, y);
        const visited = new Set();
        while (hit && !visited.has(hit)) {
            visited.add(hit);
            const shadow = roots.get(hit) || hit.shadowRoot;
            const inner = shadow?.elementFromPoint(x, y);
            if (!inner || visited.has(inner)) break;
            hit = inner;
        }
        for (let el = hit; el; el = parent(el)) {
            if (el === element) return true;
        }
        return false;
    }

    function clickPoint(rect) {
        const left = Math.max(0, rect.left), right = Math.min(win.innerWidth, rect.right);
        const top = Math.max(0, rect.top), bottom = Math.min(win.innerHeight, rect.bottom);
        if (right <= left || bottom <= top) return error("element not interactable", "Элемент за пределами окна");
        let x = Math.floor((left + right) / 2), y = Math.floor((top + bottom) / 2);
        let element = target, view = win;
        for (;;) {
            requireViewport(view);
            if (!checkPoint(element, x, y)) return error("element click intercepted", "Точка клика перекрыта");
            if (view === view.top) return {input: {kind: "click", x, y}};
            const {frame, parentView, project} = frameProjection(view);
            [x, y] = project([x, y]);
            view = parentView;
            element = frame;
        }
    }

    if (args.action === "click" && file) return error("invalid argument", "Элемент выбора файла не допускает click");
    if (args.action === "clear" && (!editable || readonly() || disabled())) {
        return error("invalid element state", "Значение элемента нельзя очистить");
    }
    if (args.action === "keys" && (file || args.files)) {
        if (!file || node.webkitdirectory || !args.files?.length || (!node.multiple && args.files.length !== 1)) {
            return error("invalid argument", "Выберите загруженные файлы в соответствии с типом поля");
        }
        if (disabled()) return error("element not interactable", "Поле выбора файла отключено");
        if (args.strict) {
            node.scrollIntoView({block: "nearest", inline: "nearest", behavior: "instant"});
            if (!node.getClientRects().length || win.getComputedStyle(node).visibility !== "visible") {
                return error("element not interactable", "Поле выбора файла скрыто");
            }
            node.focus({preventScroll: true});
            if (!node.isConnected || node.ownerDocument !== doc) return stale();
            if (node.getRootNode().activeElement !== node || disabled() || node.type !== "file" ||
                node.webkitdirectory || (!node.multiple && args.files.length !== 1)) {
                return error("element not interactable", "Поле выбора файла недоступно после фокусировки");
            }
        }
        const selection = new win.DataTransfer();
        if (node.multiple) {
            for (const previous of node.files) selection.items.add(previous);
        }
        for (const {name, type, data} of args.files) {
            const binary = win.atob(data);
            const bytes = new win.Uint8Array(binary.length);
            for (let i = 0; i < bytes.length; i++) bytes[i] = binary.charCodeAt(i);
            selection.items.add(new win.File([bytes], name, {type}));
        }
        node.files = selection.files;
        node.dispatchEvent(new win.Event("input", {bubbles: true, composed: true}));
        node.dispatchEvent(new win.Event("change", {bubbles: true}));
        return done;
    }
    if (args.action === "keys" && typeof args.text !== "string") return error("invalid argument", "Требуется строка text");
    target.scrollIntoView({block: "nearest", inline: "nearest", behavior: "instant"});
    if (!target.isConnected) return stale();
    const rect = target.getClientRects()[0];
    if (!rect || !rect.width || !rect.height || win.getComputedStyle(target).visibility !== "visible") {
        return error("element not interactable", "Элемент не отображается");
    }
    if (args.action === "click") {
        const point = clickPoint(rect);
        if (point.error || !option) return point;
        const current = () => node.isConnected && node.ownerDocument === doc && node.closest("select") === target;
        const receiver = target.multiple ? node : target;
        const mouse = type => {
            if (!current() || disabled()) return;
            receiver.dispatchEvent(new win.MouseEvent(type, {
                bubbles: true, cancelable: type !== "mousemove", view: win, detail: 1
            }));
        };
        if (target.multiple) {
            mouse("mouseover");
            mouse("mousemove");
        }
        if (current()) target.focus({preventScroll: true});
        if (current() && !disabled() && (target.multiple || !node.selected)) {
            node.selected = !node.selected;
            target.dispatchEvent(new win.Event("change", {bubbles: true}));
        }
        mouse("mouseup");
        mouse("click");
        return done;
    }
    if (args.action !== "clear" && args.action !== "keys") return error("unsupported operation", "Неизвестное действие");
    if (disabled()) return error("element not interactable", "Элемент отключён");
    if (readonly()) return error("invalid element state", "Элемент доступен только для чтения");
    if (args.action === "keys" && input && node.type === "color") {
        node.value = args.text;
        return done;
    }
    if (args.action === "clear" && !content && !node.value) return done;
    const wasFocused = node.getRootNode().activeElement === node;
    node.focus({preventScroll: true});
    if (!node.isConnected || node.ownerDocument !== doc) return stale();
    if (readonly() || disabled() || (input && node.type === "file" && !file)) {
        return error("invalid element state", "После получения фокуса поле стало недоступным для ввода");
    }
    if (node.getRootNode().activeElement !== node) return error("element not interactable", "Элемент не получил фокус");
    if (args.action === "clear") {
        if (content) node.replaceChildren();
        else node.value = "";
        if (!content) node.dispatchEvent(new win.Event("change", {bubbles: true}));
        node.blur();
        return done;
    }
    if (!wasFocused) {
        if (textarea || (input && ["text", "search", "tel", "url", "password"].includes(node.type))) {
            node.setSelectionRange(node.value.length, node.value.length);
        } else if (content) {
            const range = doc.createRange();
            range.selectNodeContents(node);
            range.collapse(false);
            const selection = win.getSelection();
            selection.removeAllRanges();
            selection.addRange(range);
        }
    }
    return {input: {kind: "keys", text: args.text}};
}
