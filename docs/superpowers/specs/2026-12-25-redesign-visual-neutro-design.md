# Redesign visual neutro — design

## Contexto

O app ("JGP Meeting") usa hoje duas identidades de marca na UI: verde JGP (`primary` no Tailwind, #30ba09) e azul Régia (`regia`, #2b4766, usado na tag `tag-navy`). O pedido é remover essas marcas do visual, deixando o app neutro — nem JGP, nem Régia — com um visual mais clean, no estilo Claude.ai / CRMs modernos.

A navegação e a organização de páginas já são enxutas (sidebar com 6 itens: Gravar, Agenda, Histórico, Perguntar, Memória, Configurações; Configurações já tem sub-abas: Geral, Modelos & APIs, Modelos de resumo, Atalhos, JGRC). Não há reorganização estrutural a fazer — o trabalho é de design system (cores/tipografia/componentes) e de identidade (nome/logo).

## Escopo

- Trocar a paleta de cores (`tailwind.config.js`) de verde JGP para uma escala neutra dessaturada (slate-teal), mantida em claro e escuro.
- Remover o token de marca `regia` e a classe `tag-navy` associada, substituindo por uma variante neutra.
- Atualizar `index.css` (`.btn-primary`, `.btn-accent`, `.chip-on`, `.tag-green`, estados ativos) para usar o novo accent.
- Trocar o nome do app de "JGP Meeting" para "Meeting" na sidebar/título, removendo o bloco de logo preto com a marca JGP.
- Varrer `src/components/*.tsx` e `src/pages/*.tsx` por cores hardcoded remanescentes (`primary-`, `regia`, `#30ba09`, verde/azul de marca) e corrigir.

## Fora de escopo

- Reorganização de navegação, fluxos ou lógica de negócio.
- Mudanças no backend Tauri (`src-tauri`).
- Cores de status universais não ligadas à marca (vermelho de "gravando", âmbar de aviso, verde de sucesso genérico) — essas permanecem, pois comunicam estado, não identidade.

## Paleta nova

- `primary` (novo accent neutro): escala slate-teal dessaturada, base ~`#3b5760`/`#44636b`, substituindo a escala verde atual ponto a ponto (50–950), mantendo contraste adequado em claro e escuro.
- `surface` (cinzas): mantém a escala atual — já é neutra. Pequenos ajustes de contraste apenas se necessário durante a implementação.
- Remove `regia` de `tailwind.config.js`. `tag-navy` em `index.css` passa a usar `surface` ou `primary` em baixa opacidade (igual ao padrão das outras tags).

## Identidade

- Sidebar (`Navigation.tsx`): nome exibido passa de "JGP Meeting" para "Meeting". Remove o bloco preto com o logo JGP (`jgpLogo`/`marca-jgp-white.png`) e o `<img>` associado; substitui por um ícone/monograma neutro simples (ex: inicial "M" num badge, ou um ícone lucide genérico) no lugar do logo.
- Subtítulo "Reuniões transcritas" mantém — é descritivo, não é marca.
- Qualquer outra referência textual a "JGP" na UI (não em dados/lógica) é avaliada durante a varredura e trocada por texto neutro quando for puramente de marca.

## Verificação

- Build do app (`npm run build` / `vite build`) sem erros após a troca de tokens.
- Inspeção visual das 6 páginas + Configurações em tema claro e escuro, confirmando ausência de verde JGP (#30ba09) e azul Régia (#2b4766) na UI.
- Grep final por `regia`, `30ba09`, `jgpLogo`, `marca-jgp` em `src/` para confirmar que não sobrou referência de marca fora do necessário (ex: nome de arquivo do asset pode ficar, mas não deve mais ser usado/importado nas telas principais).
