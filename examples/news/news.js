const headlines = await (await fetch('headlines.json')).json();
const items = headlines.map((headline) => {
  const item = document.createElement('li');
  item.textContent = headline;
  return item;
});
document.querySelector('#headlines').replaceChildren(...items);
document.querySelector('#status').textContent = `Served from ${location.origin}`;
