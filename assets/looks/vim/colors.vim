highlight clear

if exists('syntax_on')
  syntax reset
endif

set background=@mode@
let g:colors_name = 'amend4'

function! s:set(group, ink, back, style) abort
  execute 'highlight' a:group 'guifg=' . a:ink 'guibg=' . a:back 'gui=' . a:style 'cterm=' . a:style
endfunction

call s:set('Normal', '@on_surface@', '@surface@', 'NONE')
call s:set('EndOfBuffer', '@outline_variant@', 'NONE', 'NONE')
call s:set('NonText', '@outline_variant@', 'NONE', 'NONE')
call s:set('SpecialKey', '@outline_variant@', 'NONE', 'NONE')
call s:set('Cursor', '@on_primary@', '@primary@', 'NONE')
call s:set('CursorLine', 'NONE', '@surface_container_low@', 'NONE')
call s:set('CursorColumn', 'NONE', '@surface_container_low@', 'NONE')
call s:set('ColorColumn', 'NONE', '@surface_container@', 'NONE')
call s:set('LineNr', '@outline@', 'NONE', 'NONE')
call s:set('CursorLineNr', '@primary@', '@surface_container_low@', 'bold')
call s:set('SignColumn', '@on_surface_variant@', 'NONE', 'NONE')
call s:set('FoldColumn', '@outline@', 'NONE', 'NONE')
call s:set('Folded', '@on_surface_variant@', '@surface_container@', 'NONE')
call s:set('VertSplit', '@outline_variant@', 'NONE', 'NONE')
call s:set('StatusLine', '@on_secondary_container@', '@secondary_container@', 'bold')
call s:set('StatusLineNC', '@on_surface_variant@', '@surface_container@', 'NONE')
call s:set('StatusLineTerm', '@on_secondary_container@', '@secondary_container@', 'bold')
call s:set('StatusLineTermNC', '@on_surface_variant@', '@surface_container@', 'NONE')
call s:set('TabLine', '@on_surface_variant@', '@surface_container@', 'NONE')
call s:set('TabLineFill', 'NONE', '@surface_container@', 'NONE')
call s:set('TabLineSel', '@on_secondary_container@', '@secondary_container@', 'bold')
call s:set('Visual', '@on_primary_container@', '@primary_container@', 'NONE')
call s:set('VisualNOS', '@on_primary_container@', '@primary_container@', 'NONE')
call s:set('Search', '@on_tertiary_container@', '@tertiary_container@', 'NONE')
call s:set('IncSearch', '@on_primary@', '@primary@', 'NONE')
call s:set('CurSearch', '@on_primary@', '@primary@', 'NONE')
call s:set('MatchParen', '@primary@', '@surface_container_highest@', 'bold')
call s:set('Pmenu', '@on_surface@', '@surface_container_high@', 'NONE')
call s:set('PmenuSel', '@on_secondary_container@', '@secondary_container@', 'NONE')
call s:set('PmenuSbar', 'NONE', '@surface_container@', 'NONE')
call s:set('PmenuThumb', 'NONE', '@outline@', 'NONE')
call s:set('WildMenu', '@on_primary@', '@primary@', 'NONE')
call s:set('Directory', '@primary@', 'NONE', 'NONE')
call s:set('Title', '@primary@', 'NONE', 'bold')
call s:set('Question', '@primary@', 'NONE', 'NONE')
call s:set('MoreMsg', '@primary@', 'NONE', 'NONE')
call s:set('ModeMsg', '@on_surface@', 'NONE', 'bold')
call s:set('ErrorMsg', '@on_error@', '@error@', 'NONE')
call s:set('WarningMsg', '@term3@', 'NONE', 'NONE')
call s:set('DiffAdd', 'NONE', '@term2+surface*80@', 'NONE')
call s:set('DiffChange', 'NONE', '@term3+surface*85@', 'NONE')
call s:set('DiffDelete', '@term1@', '@term1+surface*85@', 'NONE')
call s:set('DiffText', 'NONE', '@term3+surface*70@', 'bold')
call s:set('SpellBad', '@error@', 'NONE', 'underline')
call s:set('SpellCap', '@term3@', 'NONE', 'underline')
call s:set('SpellLocal', '@term6@', 'NONE', 'underline')
call s:set('SpellRare', '@term5@', 'NONE', 'underline')
call s:set('Comment', '@outline@', 'NONE', 'italic')
call s:set('Constant', '@term3@', 'NONE', 'NONE')
call s:set('String', '@term2@', 'NONE', 'NONE')
call s:set('Character', '@term2@', 'NONE', 'NONE')
call s:set('Number', '@term3@', 'NONE', 'NONE')
call s:set('Boolean', '@term3@', 'NONE', 'NONE')
call s:set('Identifier', '@on_surface@', 'NONE', 'NONE')
call s:set('Function', '@primary@', 'NONE', 'NONE')
call s:set('Statement', '@term5@', 'NONE', 'NONE')
call s:set('Operator', '@on_surface_variant@', 'NONE', 'NONE')
call s:set('PreProc', '@term5@', 'NONE', 'NONE')
call s:set('Type', '@term6@', 'NONE', 'NONE')
call s:set('Special', '@term4@', 'NONE', 'NONE')
call s:set('Delimiter', '@on_surface_variant@', 'NONE', 'NONE')
call s:set('Underlined', '@primary@', 'NONE', 'underline')
call s:set('Ignore', '@outline@', 'NONE', 'NONE')
call s:set('Error', '@error@', 'NONE', 'bold')
call s:set('Todo', '@on_tertiary_container@', '@tertiary_container@', 'bold')

let g:terminal_ansi_colors = [
      \ '@term0@',
      \ '@term1@',
      \ '@term2@',
      \ '@term3@',
      \ '@term4@',
      \ '@term5@',
      \ '@term6@',
      \ '@term7@',
      \ '@term8@',
      \ '@term9@',
      \ '@term10@',
      \ '@term11@',
      \ '@term12@',
      \ '@term13@',
      \ '@term14@',
      \ '@term15@',
      \ ]
