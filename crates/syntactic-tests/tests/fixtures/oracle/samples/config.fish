# Settings
set -gx EDITOR nvim
set -U fish_greeting ""

function mkcd --description "make a folder and enter it"
    mkdir -p $argv[1]
    and cd $argv[1]
end

if test -d ~/.local/bin
    fish_add_path ~/.local/bin
end

for file in *.txt
    echo "found $file"
end

switch (uname)
    case Linux
        alias ls "ls --color=auto"
    case '*'
        echo unknown
end
