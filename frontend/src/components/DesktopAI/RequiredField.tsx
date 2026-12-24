import React from "react";

export function FieldTag({zh,kind="required"}:{zh:boolean;kind?:"required"|"optional"|"verify"|"register"|"replace"|"setup"|"select"}) {
  const text = {
    required:zh?"必填":"Required",
    optional:zh?"選填":"Optional",
    verify:zh?"驗證時必填":"Required to verify",
    register:zh?"新增專案時必填":"Required to add project",
    replace:zh?"設定新金鑰時必填":"Required for a new key",
    setup:zh?"首次設定時必填":"Required for setup",
    select:zh?"使用任務操作時必選":"Required for task actions",
  }[kind];
  return <span className={`ai-field-tag ${kind==="optional"?"ai-field-optional":"ai-field-required"}`}>{text}</span>;
}

export function ActionNeeds({zh,items,action, id}:{zh:boolean;items:string[];action:string;id:string}) {
  if(!items.length)return null;
  return <p id={id} className="ai-field-needs" aria-live="polite">
    <strong>{zh?`尚無法${action}：`:`Before you can ${action}: `}</strong>{items.join(zh?"、":", ")}
  </p>;
}
