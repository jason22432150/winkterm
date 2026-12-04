"""Private disposable X11 test application. No host desktop or user data."""
import sys
import tkinter as tk
from pathlib import Path

root = tk.Tk()
root.overrideredirect(True)
root.geometry("320x240+0+0")
root.configure(background="#2060c0")
root.bind("<Button-1>", lambda _: root.configure(background="#c02030"))
root.bind("<KeyPress-a>", lambda _: root.configure(background="#20a040"))
root.update_idletasks()
root.update()
root.focus_force()
Path(sys.argv[1]).write_text("ready\n", encoding="ascii")
root.mainloop()
