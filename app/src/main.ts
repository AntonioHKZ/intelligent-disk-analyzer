import { mount } from 'svelte'
import './tokens.css'
import './app.css'
import App from './App.svelte'

// Uma falha na interface não pode deixar a tela parada em silêncio: mostra a
// mensagem num aviso fixo, para o usuário saber o que houve e poder relatar.
function avisarFalha(motivo: unknown) {
  const texto = motivo instanceof Error ? motivo.message : String(motivo)
  let el = document.getElementById('falha')
  if (!el) {
    el = document.createElement('div')
    el.id = 'falha'
    el.setAttribute('role', 'alert')
    document.body.appendChild(el)
  }
  el.textContent = `Algo deu errado na interface: ${texto}. Se a tela não responder, feche e abra o app; se repetir, envie esta mensagem.`
}
window.addEventListener('error', (e) => avisarFalha(e.error ?? e.message))
window.addEventListener('unhandledrejection', (e) => avisarFalha(e.reason))

const app = mount(App, { target: document.getElementById('app')! })

export default app
