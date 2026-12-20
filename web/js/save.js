// IndexedDB save slots + .memp file import/export.

const DB = 'micro-empires'

function open() {
  return new Promise((res, rej) => {
    const rq = indexedDB.open(DB, 1)
    rq.onupgradeneeded = () => rq.result.createObjectStore('saves', { keyPath: 'slot' })
    rq.onsuccess = () => res(rq.result)
    rq.onerror = () => rej(rq.error)
  })
}

export async function put(slot, bytes) {
  const db = await open()
  return new Promise((res, rej) => {
    const tx = db.transaction('saves', 'readwrite')
    tx.objectStore('saves').put({ slot, bytes, at: Date.now() })
    tx.oncomplete = res
    tx.onerror = () => rej(tx.error)
  })
}

export async function get(slot) {
  const db = await open()
  return new Promise((res, rej) => {
    const tx = db.transaction('saves', 'readonly')
    const rq = tx.objectStore('saves').get(slot)
    rq.onsuccess = () => res(rq.result || null)
    rq.onerror = () => rej(rq.error)
  })
}

export async function list() {
  const db = await open()
  return new Promise((res, rej) => {
    const tx = db.transaction('saves', 'readonly')
    const rq = tx.objectStore('saves').getAllKeys()
    rq.onsuccess = () => res(rq.result || [])
    rq.onerror = () => rej(rq.error)
  })
}

export function exportFile(bytes, name) {
  const blob = new Blob([bytes], { type: 'application/octet-stream' })
  const a = document.createElement('a')
  a.href = URL.createObjectURL(blob)
  a.download = name
  a.click()
  setTimeout(() => URL.revokeObjectURL(a.href), 5000)
}

export function importFile(file) {
  return new Promise((res, rej) => {
    const r = new FileReader()
    r.onload = () => res(new Uint8Array(r.result))
    r.onerror = () => rej(r.error)
    r.readAsArrayBuffer(file)
  })
}
