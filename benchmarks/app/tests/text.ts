import { add, el, fill, phrase, prose } from '../fixtures'
import type { Test } from '../measure'

export default [
  { name: 'stream words', note: 'A chat answer: one more word at the end of a long paragraph in each frame.', setup(stage) {
    const text = prose(fill(stage), 6, 150).lastElementChild!.firstChild as Text
    return () => text.appendData(' ' + phrase(1))
  } },
  { name: 'stream paragraphs', note: 'A new paragraph at the end in each frame, in a box that scrolls to it.', setup(stage) {
    const box = fill(stage), list = prose(box, 4)
    return () => { list.append(el('p', '', phrase(30))); box.scrollTop = box.scrollHeight }
  } },
  { name: 'wrap 40 paragraphs', note: 'New line breaks for 2400 words.', setup(stage) {
    const box = prose(fill(stage), 40)
    return (i) => box.classList.toggle('narrow', i % 2 === 0)
  } },
  { name: 'shape 40 paragraphs', note: 'A new weight and letter spacing, so all text is shaped again.', setup(stage) {
    const box = prose(fill(stage), 40)
    return (i) => box.classList.toggle('wide', i % 2 === 0)
  } },
  { name: 'CJK and emoji', note: 'New text with fallback fonts in 20 paragraphs.', setup(stage) {
    const list = [...prose(fill(stage), 20, 30).children]
    const texts = ['布局 绘制 帧 样式 节点 文本 网格 缓存 滚动 图层 字形 窗口 事件 输入 渲染 构建 提交 区域', 'レイアウト 描画 フレーム スタイル 😀 🚀 🎨 ✅ 🔥 ノード テキスト グリッド']
    return (i) => { for (let k = 0; k < 20; k++) list[k].textContent = texts[(i + k) % 2].repeat(4) }
  } },
  { name: 'ellipsis of 300 names', note: 'Text that is cut with text-overflow in boxes that change width.', setup(stage) {
    const box = fill(stage)
    for (let i = 0; i < 300; i++) add(box, 'label').textContent = phrase(12)
    return (i) => box.classList.toggle('narrow', i % 2 === 0)
  } },
] satisfies Test[]
