import "../app.css";
import { mount } from "svelte";
import Picker from "./Picker.svelte";

export default mount(Picker, { target: document.getElementById("app")! });
