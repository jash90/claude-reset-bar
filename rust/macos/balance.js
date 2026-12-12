// Only inspect the rendered billing overview. Do not query private endpoints,
// browser storage, authentication tokens, or the page's network traffic.
(() => {
  const claude = location.origin === "https://platform.claude.com" &&
    /^\/(?:settings\/(?:organization\/)?|spending\/)?billing\/?$/.test(location.pathname);
  const openai = location.origin === "https://platform.openai.com" &&
    /^\/(?:settings\/organization|account)\/billing(?:\/overview)?\/?$/.test(location.pathname);
  if (!claude && !openai) return null;

  const label = claude ?
    /^(?:(?:your |current |total |available |remaining |prepaid |api )?(?:credits? )?balance|(?:remaining|available|prepaid|total) credits|credits remaining|saldo(?: środków| kredytów)?|pozostałe kredyty)\b\s*[ⓘℹ]?\s*:?\s*/i :
    /^(?:(?:api\s+)?credit balance|remaining credit balance|remaining credits|prepaid balance|available credit balance|saldo kredytów|pozostałe kredyty|saldo środków)\s*[ⓘℹ]?\s*:?\s*/i;
  const amount = /^(?:([-−]?)\s*(?:US\$|\$|USD)\s*([-−]?)([\d., ]+)|([-−]?)([\d., ]+)\s*(?:USD|US\$|\$))$/i;
  const lines = document.body.innerText.split(/\n+/).map(s => s.replace(/[\u00a0\u202f]/g, ' ').trim()).filter(Boolean);
  function parseUSD(value) {
    const m = amount.exec(value);
    if (!m || (m[1] && m[2])) return null;
    let digits = (m[3] || m[5]).trim();
    if (/^(?:\d+|\d{1,3}(?:,\d{3})+)\.\d{2}$/.test(digits)) digits = digits.replace(/,/g, '');
    else if (/^(?:\d+|\d{1,3}(?:[ .]\d{3})+),\d{2}$/.test(digits)) digits = digits.replace(/[ .]/g, '').replace(',', '.');
    else if (!/^\d+$/.test(digits)) return null;
    const [whole, fraction = '00'] = digits.split('.');
    const cents = Number(whole + fraction);
    if (!Number.isSafeInteger(cents)) return null;
    return (m[1] || m[2] || m[4]) ? -cents : cents;
  }
  // The Console toolbar repeats "Credit balance" with a rounded total.
  // Prefer the purchased-credit section when both are rendered.
  const purchased = claude ? lines.findIndex(line => /^Purchased credits are used by the API\b/i.test(line)) : -1;
  const results = new Set();
  const promotions = new Set();
  for (let i = 0; i < lines.length; i++) {
    if (claude) {
      const match = /^(?:(.+?)\s+)?promotional credits? available[.!]?$/i.exec(lines[i]);
      if (match) {
        const promo = parseUSD(match[1] || lines[i-1]);
        if (promo !== null) promotions.add(promo);
        continue;
      }
    }
    if (purchased >= 0 && i < purchased - 1) continue;
    if (!label.test(lines[i]) && !(claude && /^Credits$/i.test(lines[i]))) continue;
    // A currency may occupy its own line. Never scan past an unrelated
    // label into an auto-reload threshold, expiring grant or monthly budget.
    let j = i;
    let value = lines[i].replace(label, '');
    if (claude && /^Credits$/i.test(value)) value = '';
    if (!value) value = lines[++j];
    if (/^[ⓘℹ]$/.test(value)) value = lines[++j];
    if (claude && /^Purchased credits are used by the API\b/i.test(value)) {
      value = lines[++j];
      if (/^Promotional credits may apply\b/i.test(value)) value = lines[++j];
    }
    if (claude && /^promotional credits? available[.!]?$/i.test(lines[j+1])) continue;
    if (/^[-−]?[\d., ]+$/.test(value) && /^(?:USD|US\$|\$)$/i.test(lines[j+1])) {
      value += ' ' + lines[j+1];
    }
    if (claude && value) value = value.replace(/\s+(?:credits? (?:remaining|available)|remaining|available|in credits)$/i, '');
    const cents = parseUSD(value);
    if (cents !== null) results.add(cents);
  }
  const balance = results.size === 1 ? [...results][0] : null;
  if (promotions.size === 1) return {balance, promo: [...promotions][0]};
  return balance;
})()
