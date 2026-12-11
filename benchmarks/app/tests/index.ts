import type { Test } from '../measure'
import style from './style'
import layout from './layout'
import text from './text'
import paint from './paint'
import motion from './motion'
import scroll from './scroll'
import dom from './dom'
import input from './input'
import canvas from './canvas'

export const groups: Record<string, Test[]> = { Style: style, Layout: layout, Text: text, Paint: paint, Motion: motion, Scroll: scroll, DOM: dom, Input: input, Canvas: canvas }
