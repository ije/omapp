const { ipcRenderer } = require('electron')
ipcRenderer.send('send', 1)
ipcRenderer.invoke('invoke', 1).then(value => {
  ipcRenderer.send('send', value)
  ipcRenderer.sendSync('sync')
  ipcRenderer.send('done')
})
