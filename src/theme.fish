set -g __amend4_theme (path dirname (status filename))
set -g __amend4_read (path mtime $__amend4_theme/fish.fish)

function __amend4_prompt
    set -l own $HOME/.config/starship.toml
    set -l both $__amend4_theme/prompt.toml

    test -f $own; or return

    if not test -f $both; or test $own -nt $both; or test $__amend4_theme/starship.toml -nt $both
        begin
            echo 'palette = "amend4"'
            string match -rv '^\s*palette\s*=' <$own
            cat $__amend4_theme/starship.toml
        end >$both.$fish_pid
        and mv -f $both.$fish_pid $both
    end

    set -gx STARSHIP_CONFIG $both
end

function __amend4_follow --on-event fish_prompt
    set -l now (path mtime $__amend4_theme/fish.fish)

    if test -n "$now" -a "$now" != "$__amend4_read"
        source $__amend4_theme/fish.fish
    else
        __amend4_prompt
    end
end

__amend4_prompt
