const nav = document.querySelector('nav')!
for (const [title, href, icon] of [
  ['Website', 'https://omapp.dev', '/assets/globe.svg'],
  ['Docs', 'https://docs.omapp.dev', '/assets/docs.svg'],
  ['GitHub', 'https://github.com/ije/omapp', '/assets/github.svg'],
]) {
  const link = document.createElement('a')
  link.href = href
  link.title = title
  link.target = '_blank'
  const image = document.createElement('img')
  image.src = icon
  image.alt = title
  link.append(image)
  nav.append(link)
}
