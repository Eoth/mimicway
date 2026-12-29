// The one behaviour of the page that needs JavaScript: the buttons that copy a command. Without it they stay hidden,
// and everything else works.
const { copied } = document.body.dataset;

for (const button of document.querySelectorAll('button.copy')) {
  const label = button.textContent;
  button.hidden = false;
  button.addEventListener('click', async () => {
    await navigator.clipboard.writeText(button.parentElement.querySelector('pre').textContent);
    button.textContent = copied;
    setTimeout(() => (button.textContent = label), 2000);
  });
}
