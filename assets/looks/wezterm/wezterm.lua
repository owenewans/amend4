local wezterm = require 'wezterm'
local config = wezterm.config_builder()

config.color_scheme = 'amend4'
config.window_frame = {
  active_titlebar_bg = '@surface_container_low@',
  inactive_titlebar_bg = '@surface_container_low@',
}

return config
