# Redesign Visual Neutro Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remover a identidade visual JGP (verde) e Régia (azul) da interface do app, substituindo por uma paleta neutra dessaturada (estilo Claude.ai/CRM), e renomear o app de "JGP Meeting" para "Meeting" na UI.

**Architecture:** Troca de design tokens no Tailwind (`tailwind.config.js`) e nas classes utilitárias (`src/index.css`) — como quase todo o app já usa as classes `primary-*`/`surface-*` do Tailwind em vez de hex fixos, a maior parte da recoloração acontece automaticamente ao trocar a escala `primary` no config. Depois disso, uma varredura cirúrgica corrige os poucos pontos com cores/logo/nome hardcoded fora do sistema de tokens (achados via grep: `MeetingPrompt.tsx`, `ComplianceOverlay.tsx`, `Navigation.tsx`, `SetupWizard.tsx`, `CalendarPage.tsx`, `index.html`, `SettingsModal.tsx`). Um novo componente `AppMark` substitui o logo JGP nos 4 lugares onde ele aparece.

**Tech Stack:** React + TypeScript, Tailwind CSS, Vite, Tauri (não tocado neste plano).

**Não há suíte de testes automatizados no projeto** (`package.json` só tem `dev`/`build`/`preview`/`tauri`). A verificação de cada tarefa é: `npm run build` sem erros (checa TypeScript + bundling) e, quando relevante, uma inspeção visual rápida via `npm run dev`.

---

## Task 1: Nova paleta neutra no Tailwind

**Files:**
- Modify: `tailwind.config.js:7-37`

- [ ] **Step 1: Trocar a escala `primary` (verde JGP) por uma escala slate-teal neutra**

Em `tailwind.config.js`, substitua o bloco `primary` (linhas 9-21) por:

```js
        primary: {
          50: "#f1f5f5",
          100: "#dde7e8",
          200: "#bfd1d3",
          300: "#96b3b6",
          400: "#6c8f93",
          500: "#4c6f73",
          600: "#3d5a5e",
          700: "#33494d",
          800: "#2b3d40",
          900: "#243336",
          950: "#141d1f",
        },
```

- [ ] **Step 2: Remover o token `regia`**

Remova a linha:

```js
        regia: "#2b4766",
```

do bloco `colors` (estava logo após o bloco `surface`).

- [ ] **Step 3: Rodar o build para garantir que o Tailwind compila**

Run: `npm run build`
Expected: build conclui sem erro de Tailwind/PostCSS (erros de TypeScript em outras partes, se houver, serão tratados nas tarefas seguintes que tocam `regia`/`jgpLogo` — nesta etapa o único erro aceitável é relacionado a `regia` não existir mais, que será resolvido na Task 2).

- [ ] **Step 4: Commit**

```bash
git add tailwind.config.js
git commit -m "feat(design): troca paleta primary para tom neutro e remove token regia"
```

---

## Task 2: `.tag-navy` sem o token `regia`

**Files:**
- Modify: `src/index.css:197`

- [ ] **Step 1: Atualizar a classe `.tag-navy`**

Troque:

```css
  .tag-navy { @apply bg-[#e3e9f1] text-regia dark:bg-regia/40 dark:text-[#9fb7d6]; }
```

por:

```css
  .tag-navy { @apply bg-primary-500/10 text-primary-700 dark:bg-primary-500/20 dark:text-primary-300; }
```

- [ ] **Step 2: Rodar o build**

Run: `npm run build`
Expected: sem erros de CSS/Tailwind (o token `regia` não é mais referenciado em nenhum arquivo CSS).

- [ ] **Step 3: Commit**

```bash
git add src/index.css
git commit -m "fix(design): tag-navy usa accent neutro em vez do token regia"
```

---

## Task 3: Componente `AppMark` (monograma neutro)

**Files:**
- Create: `src/components/AppMark.tsx`

- [ ] **Step 1: Criar o componente**

```tsx
// components/AppMark.tsx
// Monograma neutro do app — substitui o antigo logo JGP na sidebar e nas janelas flutuantes.

import React from "react";
import clsx from "clsx";

interface AppMarkProps {
  /** Tamanho do badge em px (lado do quadrado). */
  size?: number;
  className?: string;
}

export const AppMark: React.FC<AppMarkProps> = ({ size = 30, className }) => (
  <div
    className={clsx(
      "flex-shrink-0 rounded-lg bg-primary-600 flex items-center justify-center text-white font-bold select-none pointer-events-none",
      className
    )}
    style={{ width: size, height: size, fontSize: Math.round(size * 0.45) }}
  >
    M
  </div>
);
```

- [ ] **Step 2: Rodar o build**

Run: `npm run build`
Expected: compila sem erros (componente ainda não é usado em lugar nenhum, então não há risco de quebra).

- [ ] **Step 3: Commit**

```bash
git add src/components/AppMark.tsx
git commit -m "feat(design): adiciona componente AppMark (monograma neutro)"
```

---

## Task 4: Sidebar (`Navigation.tsx`) — nome e logo

**Files:**
- Modify: `src/components/Navigation.tsx:10, 63-73`

- [ ] **Step 1: Trocar o import do logo pelo `AppMark`**

Troque a linha:

```tsx
import jgpLogo from "../assets/marca-jgp-white.png";
```

por:

```tsx
import { AppMark } from "./AppMark";
```

- [ ] **Step 2: Trocar o bloco de marca na sidebar**

Troque:

```tsx
      {/* Marca */}
      <div className="flex items-center gap-2.5 px-2 pb-4 pt-1">
        <div className="w-[30px] h-[30px] rounded-lg bg-black border border-surface-700 flex items-center justify-center">
          <img src={jgpLogo} alt="JGP" className="h-3 pointer-events-none" />
        </div>
        <div className="leading-tight">
          <div className="text-sm font-bold tracking-tight text-surface-950 dark:text-surface-100">JGP Meeting</div>
          <div className="text-[11px] text-surface-500">Reuniões transcritas</div>
        </div>
      </div>
```

por:

```tsx
      {/* Marca */}
      <div className="flex items-center gap-2.5 px-2 pb-4 pt-1">
        <AppMark size={30} />
        <div className="leading-tight">
          <div className="text-sm font-bold tracking-tight text-surface-950 dark:text-surface-100">Meeting</div>
          <div className="text-[11px] text-surface-500">Reuniões transcritas</div>
        </div>
      </div>
```

- [ ] **Step 3: Rodar o build**

Run: `npm run build`
Expected: compila sem erros.

- [ ] **Step 4: Visualizar a sidebar**

Run: `npm run dev`, abra o app, confirme que a sidebar mostra o badge "M" neutro e o texto "Meeting" em vez do logo preto com "JGP Meeting", em tema claro e escuro (alterne o tema em Configurações → Geral).

- [ ] **Step 5: Commit**

```bash
git add src/components/Navigation.tsx
git commit -m "feat(design): sidebar usa AppMark e nome 'Meeting' em vez do logo/nome JGP"
```

---

## Task 5: `ComplianceOverlay.tsx` — logo da janela flutuante de gravação

**Files:**
- Modify: `src/components/ComplianceOverlay.tsx:8, 135-146`

- [ ] **Step 1: Trocar o import**

Troque:

```tsx
import jgpLogo from "../assets/marca-jgp-white.png";
```

por:

```tsx
import { AppMark } from "./AppMark";
```

- [ ] **Step 2: Trocar o bloco do logo**

Troque:

```tsx
      {/* Logo JGP */}
      <img
        src={jgpLogo}
        alt="JGP"
        style={{
          height: 18,
          width: "auto",
          opacity: 0.85,
          flexShrink: 0,
          pointerEvents: "none",
        }}
      />
```

por:

```tsx
      {/* Marca */}
      <AppMark size={18} />
```

- [ ] **Step 3: Rodar o build**

Run: `npm run build`
Expected: compila sem erros.

- [ ] **Step 4: Commit**

```bash
git add src/components/ComplianceOverlay.tsx
git commit -m "feat(design): overlay de gravação usa AppMark em vez do logo JGP"
```

---

## Task 6: `MeetingPrompt.tsx` — logo e cor verde hardcoded

**Files:**
- Modify: `src/components/MeetingPrompt.tsx:9, 48-64`

- [ ] **Step 1: Trocar o import**

Troque:

```tsx
import jgpLogo from "../assets/marca-jgp-white.png";
```

por:

```tsx
import { AppMark } from "./AppMark";
```

- [ ] **Step 2: Trocar logo e cores hardcoded**

Troque o bloco:

```tsx
    <div
      data-tauri-drag-region
      className="h-screen w-screen flex items-center gap-3 px-3 rounded-xl text-white select-none"
      style={{ background: "rgba(12,15,23,0.96)", border: "1px solid rgba(47,185,9,0.5)" }}
    >
      <img src={jgpLogo} alt="JGP" className="h-5 opacity-90 pointer-events-none" />
      <div className="flex-1 min-w-0 pointer-events-none">
        <div className="text-[11px] text-white/60">Reunião começando · {hhmm(meeting.starts_at)}</div>
        <div className="text-sm font-semibold truncate">{meeting.subject || "Reunião"}</div>
        {who && <div className="text-[11px] text-white/70 truncate">{who}</div>}
      </div>
      <button
        onClick={record}
        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-[#2fb909] hover:bg-[#269507]"
      >
        <Mic className="w-3.5 h-3.5" /> Gravar
      </button>
```

por:

```tsx
    <div
      data-tauri-drag-region
      className="h-screen w-screen flex items-center gap-3 px-3 rounded-xl text-white select-none"
      style={{ background: "rgba(12,15,23,0.96)", border: "1px solid rgba(76,111,115,0.5)" }}
    >
      <AppMark size={20} />
      <div className="flex-1 min-w-0 pointer-events-none">
        <div className="text-[11px] text-white/60">Reunião começando · {hhmm(meeting.starts_at)}</div>
        <div className="text-sm font-semibold truncate">{meeting.subject || "Reunião"}</div>
        {who && <div className="text-[11px] text-white/70 truncate">{who}</div>}
      </div>
      <button
        onClick={record}
        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-primary-500 hover:bg-primary-600"
      >
        <Mic className="w-3.5 h-3.5" /> Gravar
      </button>
```

- [ ] **Step 3: Rodar o build**

Run: `npm run build`
Expected: compila sem erros.

- [ ] **Step 4: Commit**

```bash
git add src/components/MeetingPrompt.tsx
git commit -m "feat(design): janela de prompt de reunião usa AppMark e accent neutro"
```

---

## Task 7: `SetupWizard.tsx` — logo e nome do app no onboarding

**Files:**
- Modify: `src/components/SetupWizard.tsx:29, 104, 224, 444-449, 678`

- [ ] **Step 1: Trocar o import**

Troque:

```tsx
import jgpLogo from "../assets/marca-jgp-white.png";
```

por:

```tsx
import { AppMark } from "./AppMark";
```

- [ ] **Step 2: Trocar o logo pequeno na ilustração do tour (linha ~104)**

Troque:

```tsx
      <img src={jgpLogo} alt="JGP" style={{ height: 14, opacity: 0.85 }} />
```

por:

```tsx
      <AppMark size={14} />
```

- [ ] **Step 3: Renomear o título do tour (linha ~224)**

Troque:

```tsx
          O que o JGP Meeting faz
```

por:

```tsx
          O que o Meeting faz
```

- [ ] **Step 4: Trocar o logo e nome na tela de boas-vindas (linhas ~443-449)**

Troque:

```tsx
            <div className="w-20 h-20 rounded-2xl bg-surface-900 dark:bg-surface-800 flex items-center justify-center shadow-lg">
              <img src={jgpLogo} alt="JGP" className="h-8 w-auto" />
            </div>
            <div>
              <h2 className="text-2xl font-bold text-surface-900 dark:text-surface-100 mb-2">
                JGP Meeting
              </h2>
```

por:

```tsx
            <AppMark size={80} className="rounded-2xl shadow-lg" />
            <div>
              <h2 className="text-2xl font-bold text-surface-900 dark:text-surface-100 mb-2">
                Meeting
              </h2>
```

Note: `AppMark` já tem `rounded-lg` por padrão; a classe `rounded-2xl` passada em `className` sobrescreve via `clsx` (ambas as classes de borda coexistiriam, então ajuste o componente se necessário — ver Step 5).

- [ ] **Step 5: Ajustar `AppMark` para permitir sobrescrever o arredondamento**

Em `src/components/AppMark.tsx`, o `rounded-lg` da classe base pode conflitar com um `rounded-2xl` passado via `className` (Tailwind não garante qual "ganha" quando duas classes de border-radius coexistem na mesma string — depende da ordem no CSS gerado). Para evitar isso, remova `rounded-lg` da classe base e passe-o explicitamente onde for usado:

Em `src/components/AppMark.tsx`, troque:

```tsx
      "flex-shrink-0 rounded-lg bg-primary-600 flex items-center justify-center text-white font-bold select-none pointer-events-none",
```

por:

```tsx
      "flex-shrink-0 bg-primary-600 flex items-center justify-center text-white font-bold select-none pointer-events-none",
```

Depois, atualize os 3 usos já feitos nas Tasks 4-6 para incluir `rounded-lg` explicitamente:
- `src/components/Navigation.tsx`: `<AppMark size={30} className="rounded-lg" />`
- `src/components/ComplianceOverlay.tsx`: `<AppMark size={18} className="rounded-md" />`
- `src/components/MeetingPrompt.tsx`: `<AppMark size={20} className="rounded-md" />`
- `src/components/SetupWizard.tsx` (ilustração do tour, Step 2 acima): `<AppMark size={14} className="rounded" />`
- `src/components/SetupWizard.tsx` (boas-vindas, Step 4 acima): `<AppMark size={80} className="rounded-2xl shadow-lg" />`

- [ ] **Step 6: Renomear a confirmação final (linha ~678)**

Troque:

```tsx
              O JGP Meeting está configurado. Clique em "Começar" para iniciar sua primeira gravação.
```

por:

```tsx
              O Meeting está configurado. Clique em "Começar" para iniciar sua primeira gravação.
```

- [ ] **Step 7: Rodar o build**

Run: `npm run build`
Expected: compila sem erros.

- [ ] **Step 8: Visualizar o onboarding**

Run: `npm run dev`. Se houver uma forma de reabrir o `SetupWizard` (ex: limpando o estado de "setup concluído" em `storageService`/configurações locais, ou um flag de dev), abra-o e confirme visualmente as 3 telas alteradas (tour, boas-vindas, confirmação final). Se não houver atalho de dev para reabrir o wizard, pelo menos confirme por leitura de código que os três pontos foram trocados corretamente (os Steps 1-6 já garantem isso) e siga.

- [ ] **Step 9: Commit**

```bash
git add src/components/SetupWizard.tsx src/components/AppMark.tsx src/components/Navigation.tsx src/components/ComplianceOverlay.tsx src/components/MeetingPrompt.tsx
git commit -m "feat(design): onboarding usa AppMark e nome 'Meeting'; AppMark permite customizar o arredondamento"
```

---

## Task 8: `CalendarPage.tsx` — avatares de participantes externos (`bg-regia`)

**Files:**
- Modify: `src/pages/CalendarPage.tsx:197, 353, 415`

- [ ] **Step 1: Trocar `bg-regia` pelo accent neutro (linha ~197)**

Troque:

```tsx
                                                    p.internal ? "bg-surface-200 dark:bg-surface-700 text-surface-700 dark:text-surface-200" : "bg-regia text-white",
```

por:

```tsx
                                                    p.internal ? "bg-surface-200 dark:bg-surface-700 text-surface-700 dark:text-surface-200" : "bg-primary-600 text-white",
```

- [ ] **Step 2: Trocar `bg-regia` pelo accent neutro (linha ~415)**

Troque:

```tsx
                                    ext ? "bg-regia text-white" : "bg-surface-200 dark:bg-surface-700 text-surface-700 dark:text-surface-200")}>
```

por:

```tsx
                                    ext ? "bg-primary-600 text-white" : "bg-surface-200 dark:bg-surface-700 text-surface-700 dark:text-surface-200")}>
```

- [ ] **Step 3: Ajustar o texto de marca na linha ~353**

Troque:

```tsx
                                                    <p className="text-xs text-surface-500">Registrada no JGRC sem gravação do JGP Meeting.</p>
```

por:

```tsx
                                                    <p className="text-xs text-surface-500">Registrada no JGRC sem gravação.</p>
```

- [ ] **Step 4: Rodar o build**

Run: `npm run build`
Expected: compila sem erros (o token `regia` não é mais referenciado em nenhum lugar do código — confirme com o grep do Step 5).

- [ ] **Step 5: Confirmar que não sobrou nenhuma referência a `regia`/`bg-regia`/`text-regia` fora do seletor de empresa do JGRC**

Run: `grep -rn "regia" src/ --include=*.tsx --include=*.css`
Expected: a única ocorrência restante deve ser em `src/components/JgrcExportModal.tsx` (o seletor `"jgp" | "regia"` de empresa para exportação no JGRC — é dado de negócio real, não cor/marca, e fica fora do escopo deste redesign).

- [ ] **Step 6: Commit**

```bash
git add src/pages/CalendarPage.tsx
git commit -m "fix(design): avatares de participantes externos usam accent neutro em vez de bg-regia"
```

---

## Task 9: Título da janela e textos residuais de marca

**Files:**
- Modify: `index.html:7`
- Modify: `src/components/SettingsModal.tsx:787`

- [ ] **Step 1: Trocar o título da página**

Em `index.html`, troque:

```html
    <title>JGP Meeting</title>
```

por:

```html
    <title>Meeting</title>
```

- [ ] **Step 2: Ajustar a descrição do comportamento de minimizar para a bandeja**

Em `src/components/SettingsModal.tsx:787`, troque:

```tsx
        description="Fechar a janela (X) deixa o JGP Meeting rodando na bandeja do Windows (setinha ^ perto do relógio), inclusive gravando. Clique no ícone para abrir; o menu do ícone para, entra em fora do registro e marca momento. Para sair de vez: menu do ícone → Sair."
```

por:

```tsx
        description="Fechar a janela (X) deixa o app rodando na bandeja do Windows (setinha ^ perto do relógio), inclusive gravando. Clique no ícone para abrir; o menu do ícone para, entra em fora do registro e marca momento. Para sair de vez: menu do ícone → Sair."
```

- [ ] **Step 3: Rodar o build**

Run: `npm run build`
Expected: compila sem erros.

- [ ] **Step 4: Commit**

```bash
git add index.html src/components/SettingsModal.tsx
git commit -m "fix(design): remove referências residuais ao nome 'JGP Meeting' no título e em textos da UI"
```

---

## Task 10: Varredura final de verificação

**Files:** nenhum (apenas checagem — não deve haver mudanças de código nesta tarefa, a menos que algo inesperado seja encontrado)

- [ ] **Step 1: Grep por cores de marca remanescentes**

Run:

```bash
grep -rn "#30ba09\|#22a007\|#2fb909\|#269507\|196209\|1a7d06\|2b4766" src/ index.html
```

Expected: nenhum resultado (todas as instâncias foram tratadas nas Tasks 1-9). Se algo aparecer, corrija seguindo o mesmo padrão das tarefas anteriores (trocar hex fixo por classe `primary-*`/`surface-*`) antes de prosseguir.

- [ ] **Step 2: Grep por `jgpLogo`/`marca-jgp` fora do necessário**

Run:

```bash
grep -rln "jgpLogo\|marca-jgp" src/
```

Expected: nenhum resultado — todos os 4 usos (`Navigation.tsx`, `ComplianceOverlay.tsx`, `MeetingPrompt.tsx`, `SetupWizard.tsx`) foram substituídos por `AppMark` nas Tasks 4-7. O arquivo de imagem `src/assets/marca-jgp-white.png` pode continuar existindo em disco (não precisa ser deletado), só não deve mais ser importado.

- [ ] **Step 3: Grep por "JGP Meeting" residual na UI**

Run:

```bash
grep -rn "JGP Meeting" src/ index.html
```

Expected: nenhum resultado em código de UI. Comentários de cabeçalho de arquivo (ex: `// Ponto de entrada da aplicação React do JGP Meeting.` em `src/main.tsx`, `// types/index.ts — JGP Meeting`) são comentários de desenvolvedor, não UI — podem ficar como estão (fora do escopo deste redesign, que é sobre o que o usuário vê).

- [ ] **Step 4: Build final completo**

Run: `npm run build`
Expected: build conclui sem erros.

- [ ] **Step 5: Smoke test visual**

Run: `npm run dev`. Navegue pelas 6 páginas (Gravar, Agenda, Histórico, Perguntar, Memória, Configurações) e pelas 5 sub-abas de Configurações, em tema claro e escuro. Confirme:
- Nenhum verde JGP (#30ba09) ou azul Régia (#2b4766) visível.
- Botões primários, chips selecionados e estados ativos usam o novo tom neutro slate-teal.
- Sidebar mostra "Meeting" com o badge "M" neutro.

Se algo visualmente destoar (ex: contraste ruim em algum estado específico), ajuste a escala `primary` em `tailwind.config.js` (Task 1) e rode o build de novo — não é necessário criar uma tarefa nova para isso, é parte do refinamento desta verificação final.

- [ ] **Step 6: Commit (se houver ajustes do Step 5)**

Se o Step 5 não exigiu nenhuma mudança, não há o que commitar nesta tarefa. Se exigiu ajustes de contraste na paleta:

```bash
git add tailwind.config.js
git commit -m "fix(design): ajusta contraste da paleta neutra após verificação visual"
```
