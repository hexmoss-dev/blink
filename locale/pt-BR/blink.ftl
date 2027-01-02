translator-credits = sachesi <xsachesi@pm.me>
app-summary = Editar Markdown com prévia ao vivo
app-title = Editor Markdown
menu-file = Arquivo
menu-edit = Editar
menu-view = Visualizar
menu-window = Janela
close-active-tab = Fechar aba
close-window = Fechar janela
undo = Desfazer
redo = Refazer
cut = Recortar
copy = Copiar
paste = Colar
select-all = Selecionar tudo
sidebar = Barra lateral
window-title = { $name } — Editor Markdown
window-title-modified = • { $name } — Editor Markdown
untitled-document = Documento sem título
untitled-filename = Sem título.md
untitled-stem = Sem título
no-document-open = Nenhum documento aberto
pick-file-sidebar = Escolha um arquivo na barra lateral

mode-edit = Editar
mode-preview = Prévia
mode-split = Dividido
mode-edit-tooltip = Editar documento
mode-preview-tooltip = Visualizar documento
mode-split-tooltip = Visualização dividida

open-document = Abrir documento
save-document = Salvar documento
new-document = Novo documento
open-folder = Abrir pasta…
open-recent = Abrir recente
no-recent-items = Nenhum arquivo ou pasta recente
recent-folders = Pastas
recent-files = Arquivos
save-as = Salvar como…
export-html = Exportar como HTML…
export-pdf = Exportar como PDF…
focus-mode = Modo foco
exit-focus-mode = Sair do modo foco
preferences = Preferências
content-width = Largura do conteúdo
content-width-px = { $width } px

move-to-new-window = Mover para nova janela
close-other-tabs = Fechar outras
close-tab = Fechar

search-files = Pesquisar arquivos
no-markdown-files = Nenhum arquivo Markdown
no-markdown-files-desc = Não há arquivos Markdown nesta pasta nem em suas subpastas
no-results-found = Nenhum resultado encontrado
try-different-search = Tente outra pesquisa
folder-truncated = { $count ->
    [one] Apenas o primeiro { $count } arquivo é exibido
   *[other] Apenas os primeiros { $count } arquivos são exibidos
}
open-in-new-window = Abrir em nova janela
copy-path = Copiar caminho
show-in-files = Mostrar em Arquivos
path-copied = Caminho copiado

alert-note = Nota
alert-tip = Dica
alert-important = Importante
alert-warning = Aviso
alert-caution = Cuidado
copy-code = Copiar código
code-copied = Código copiado
details-summary = Detalhes
task-checked = Tarefa concluída
task-unchecked = Tarefa pendente
linked-file-missing = O arquivo vinculado não existe

find = Localizar
find-replace = Localizar e substituir
search-placeholder = Localizar
replace-placeholder = Substituir
previous-match = Ocorrência anterior
next-match = Próxima ocorrência
close-search = Fechar busca
replace = Substituir
replace-all = Substituir tudo
case-sensitive = Diferenciar maiúsculas
match-case-label = Aa
no-matches = Nenhuma ocorrência
match-of-total = { $total ->
    [one] { $current } de { $total } ocorrência
   *[other] { $current } de { $total } ocorrências
}
matches-replaced = { $count ->
    [one] { $count } ocorrência substituída
   *[other] { $count } ocorrências substituídas
}

word-count = { $count ->
    [one] { $count } palavra
   *[other] { $count } palavras
}
char-count = { $count ->
    [one] { $count } caractere
   *[other] { $count } caracteres
}
cursor-position = Lin { $line }, Col { $col }

prefs-appearance = Aparência
prefs-style = Estilo
style-system = Sistema
style-light = Claro
style-dark = Escuro
prefs-content-width-desc = Largura máxima do editor e da prévia
prefs-text-font = Fonte de texto
prefs-text-font-desc = Para a prévia e documentos exportados
prefs-monospace-font = Fonte monoespaçada
prefs-monospace-font-desc = Para o editor e código
prefs-use-system-font = Usar fonte do sistema
prefs-windows = Janelas
prefs-open-in-tabs = Abrir documentos em abas
prefs-open-in-tabs-desc = Caso contrário, cada documento abre em sua própria janela
prefs-editor = Editor
prefs-wrap-text = Quebrar texto
prefs-line-numbers = Números de linha
prefs-highlight-current-line = Destacar linha atual
prefs-shade-alternate-lines = Sombrear linhas alternadas
prefs-tab-width = Largura da tabulação

unsaved-changes-title = Alterações não salvas
unsaved-changes-body = “{ $name }” tem alterações não salvas. Deseja fechar sem salvar?
unsaved-changes-many-body = { $others ->
    [one] “{ $first }” e mais { $others } documento têm alterações não salvas. Deseja fechar sem salvar?
   *[other] “{ $first }” e mais { $others } documentos têm alterações não salvas. Deseja fechar sem salvar?
}
cancel = Cancelar
save = Salvar
recover-title = Recuperar documento não salvo?
recover-body = Alterações não salvas em “{ $name }” foram encontradas de uma sessão anterior.
discard = Descartar
restore = Restaurar
conflict-banner-modified = “{ $name }” foi alterado no disco: salvamento automático pausado
conflict-banner-deleted = “{ $name }” foi excluído do disco: salve para manter suas alterações
reload = Recarregar
overwrite = Sobrescrever

markdown-files = Arquivos Markdown
all-files = Todos os arquivos
html-files = Arquivos HTML
pdf-files = Arquivos PDF
error-open-file = Não foi possível abrir “{ $name }”: { $reason }
error-file-too-large = “{ $name }” é grande demais para abrir
error-save-file = Não foi possível salvar “{ $name }”: { $reason }
error-save-already-open = “{ $name }” já está aberto em outra aba
error-file-dialog = Não foi possível abrir o diálogo de arquivos: { $error }
error-export = Não foi possível exportar o arquivo: { $reason }
exported-file = “{ $name }” exportado
saved-file = “{ $name }” salvo
autosave-failed = Falha no salvamento automático de “{ $name }”: { $reason }
folder-missing = A pasta “{ $name }” não existe mais
unsaved-tabs-kept = { $count ->
    [one] { $count } aba não salva mantida aberta
   *[other] { $count } abas não salvas mantidas abertas
}

shortcuts-documents = Documentos
shortcuts-editing = Edição
shortcuts-view = Visualizar
shortcut-bold = Negrito
shortcut-italic = Itálico
shortcut-link = Link
shortcut-zoom-in = Ampliar
shortcut-zoom-out = Reduzir
shortcut-zoom-reset = Redefinir zoom
shortcut-next-tab = Próxima aba
shortcut-prev-tab = Aba anterior
