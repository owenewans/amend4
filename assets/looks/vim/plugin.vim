if exists('g:amend4_loaded')
  finish
endif

let g:amend4_loaded = 1

if has('termguicolors') && ($COLORTERM ==# 'truecolor' || $COLORTERM ==# '24bit' || has('gui_running'))
  set termguicolors
  colorscheme amend4
endif
