" Settings
set nocompatible
set number relativenumber
let g:mapleader = ","

function! s:Distance(x1, y1, x2, y2) abort
  let l:dx = a:x2 - a:x1
  let l:dy = a:y2 - a:y1
  return sqrt(l:dx * l:dx + l:dy * l:dy)
endfunction

augroup orbit
  autocmd!
  autocmd FileType rust setlocal shiftwidth=4
augroup END

nnoremap <leader>w :write<CR>
if has('nvim')
  echo "neovim"
endif
