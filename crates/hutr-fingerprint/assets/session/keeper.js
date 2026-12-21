'use strict';

(() => {
    const element = id => document.getElementById('keeper-' + id);
    const actions = ['fill', 'shortcut', 'save', 'update'];
    const labels = {
        login:'Найдены поля логина и пароля.',
        username:'Найден логин. На следующем шаге снова откройте «Пароли».',
        password:'Найдено поле пароля. Будет заполнено только оно.',
        none:'Нет однозначной формы входа. Создать или обновить запись можно вручную.'
    };
    const reset = () => {
        for (const action of actions) element(action).disabled = true;
    };
    let page;
    const run = async action => {
        reset();
        element('status').textContent = action === 'inspect' ? 'Проверяем страницу…' : 'Запрашиваем подтверждение…';
        try {
            const result = await chrome.runtime.sendMessage({type:'keeper', action, ...page});
            if (result.error) {
                element('status').textContent = result.error;
            } else if (result.shortcut) {
                window.close();
            } else if (result.accepted) {
                element('status').textContent = 'Продолжите в окне Hutr. Запрос действует 90 секунд.';
            } else {
                page = result;
                element('site').textContent = page.origin;
                element('status').textContent = labels[page.fields];
                element('shortcut').disabled = element('fill').disabled = page.fields === 'none';
                element('save').disabled = element('update').disabled = false;
            }
        } catch {
            element('status').textContent = 'Повторно откройте расширение Hutr.';
        }
    };
    element('tab').addEventListener('click', () => {
        element('site').textContent = '';
        run('inspect');
    });
    for (const action of actions) element(action).addEventListener('click', () => run(action));
})();
