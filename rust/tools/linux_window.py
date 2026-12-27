#!/usr/bin/env python3
"""Чужое окно для проверки слоя Linux: Kira --check с KIRA_CHECK_INPUT=1 читает его, нажимает и печатает."""
import gi
gi.require_version('Gtk', '3.0')
from gi.repository import Gtk
w = Gtk.Window(title='Проверка Киры', default_width=420, default_height=260)
b = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, margin=12)
name, secret, say, hit = Gtk.Entry(placeholder_text='Имя'), Gtk.Entry(visibility=False), Gtk.Label(label='Нажато: 0'), Gtk.Button(label='Поздороваться')
name.get_accessible().set_name('Имя'); secret.get_accessible().set_name('Пароль')
n = [0]
def on(_):
    n[0] += 1; say.set_text(f'Нажато: {n[0]}')
hit.connect('clicked', on); w.connect('destroy', Gtk.main_quit)
for x in (say, hit, name, secret): b.pack_start(x, False, False, 0)
w.add(b); w.show_all(); Gtk.main()
