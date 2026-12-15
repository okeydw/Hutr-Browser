function cleanLink(event) {
  const link = event.composedPath().find(item => item instanceof HTMLAnchorElement || item instanceof HTMLAreaElement);
  if (!link || !link.hasAttribute('href') || link.hasAttribute('download')) return;
  const cleaned = cleanedAddress(link.href, location.hostname, options);
  if (cleaned !== link.href) link.href = cleaned;
}

function cleanedAddress(href, originHost, options) {
  const url = new URL(href);
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return href;
  const exempt = host => options.exceptions.some(domain => host === domain || host.endsWith('.' + domain));
  if (exempt(originHost) || exempt(url.hostname)) return href;
  const parameters = url.search.slice(1).split('&').map(raw => ({
    raw, name: new URLSearchParams(raw).keys().next().value
  }));
  if (parameters.some(parameter => options.protected.includes(parameter.name?.toLowerCase()))) return href;
  const kept = parameters.filter(parameter => !options.keys.includes(parameter.name));
  if (parameters.length === kept.length) return href;
  url.search = kept.map(parameter => parameter.raw).join('&');
  return url.href;
}

if (typeof options !== 'undefined') {
  window.addEventListener('click', cleanLink, true);
  window.addEventListener('auxclick', cleanLink, true);
}
